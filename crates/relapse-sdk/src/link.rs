// SPDX-License-Identifier: GPL-3.0-or-later
//! Stays connected to every running client, sends scripts and brings back what they print.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use smol::{
    Task, Timer,
    channel::{Receiver, Sender, bounded, unbounded},
};

use crate::{
    Channel, Client, Error, ErrorCode, Result,
    discovery::{self, AT_ONCE},
    main_channel,
    transport::{self, within},
};

const OUTPUT_CHANNEL: &str = "relapsegtk.session.v2";
/// Tells which server the game is in, and takes over the game's rconsole functions.
const CONSOLE_CHANNEL: &str = "relapsegtk.console.v3";
const CONSOLE_SCRIPT: &str = include_str!("../luau/console.luau");
/// Tells what is in the game, for suggestions. Only reads.
const LOOKUP_CHANNEL: &str = "lapse.datamodel.v1";
const LOOKUP_SCRIPT: &str = include_str!("../luau/datamodel.luau");
const OUTPUT_KEY: &str = "__relapsegtk_session_v2";
const OUTPUT_SCRIPT: &str = include_str!("../luau/session.luau");
/// Between tries to get the output back.
const BACKOFF: [u64; 5] = [1, 2, 5, 10, 30];
const SCAN: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// The client's socket.
    pub id: PathBuf,
    pub profile: String,
    /// In a game that takes scripts.
    pub ready: bool,
}

/// Where a client is playing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub place: String,
    /// The server.
    pub job: String,
    /// The game's title, if Roblox told it in time.
    pub name: Option<String>,
}

#[derive(Debug)]
pub enum Event {
    /// Everything that runs. Sent when something changed, and after `refresh`.
    Clients(Vec<Running>),
    /// `Ok` means Relapse took the script, not that it ran.
    Sent { profile: String, result: Result<()> },
    Output {
        profile: String,
        level: String,
        text: String,
    },
}

enum Message {
    Refresh,
    Execute {
        clients: Vec<PathBuf>,
        name: String,
        source: String,
    },
    Run {
        client: PathBuf,
        name: &'static str,
        source: &'static str,
        answer: Sender<Result<()>>,
    },
    Place(PathBuf, Sender<Result<Place>>),
    Look(PathBuf, Value, Sender<Result<Value>>),
    Scanned(Vec<Client>),
    Main(PathBuf, main_channel::Event),
}

/// Ends when dropped.
pub struct Link {
    messages: Sender<Message>,
    _task: Task<()>,
}

impl Link {
    /// Looks for clients in `directory`, usually `discovery::DIRECTORY`.
    pub fn start(directory: PathBuf) -> (Self, Receiver<Event>) {
        let (events, received) = unbounded();
        let (messages, inbox) = unbounded();
        let state = State {
            directory: directory.into(),
            events,
            messages: messages.clone(),
            games: HashMap::new(),
            reported: None,
            scan: None,
            refresh: false,
        };
        let link = Self {
            messages,
            _task: smol::spawn(state.run(inbox)),
        };
        (link, received)
    }

    /// Looks for clients now, and reports them even if nothing changed.
    pub fn refresh(&self) {
        self.messages.try_send(Message::Refresh).ok();
    }

    /// Each client answers with an `Event::Sent`.
    pub fn execute(&self, clients: &[PathBuf], name: &str, source: &str) {
        let message = Message::Execute {
            clients: clients.to_vec(),
            name: name.to_owned(),
            source: source.to_owned(),
        };
        self.messages.try_send(message).ok();
    }

    /// Runs one of our own scripts, without events about it.
    pub fn run(
        &self,
        client: &Path,
        name: &'static str,
        source: &'static str,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let (answer, answered) = bounded(1);
        let client = client.to_owned();
        self.messages
            .try_send(Message::Run {
                client,
                name,
                source,
                answer,
            })
            .ok();
        async move { answered.recv().await.unwrap_or_else(|_| Err(gone())) }
    }

    /// Asks a client which server it's in. Takes up to a few seconds.
    pub fn place(&self, client: &Path) -> impl Future<Output = Result<Place>> + Send + use<> {
        let (answer, answered) = bounded(1);
        self.messages
            .try_send(Message::Place(client.to_owned(), answer))
            .ok();
        async move { answered.recv().await.unwrap_or_else(|_| Err(gone())) }
    }

    pub fn lookups(&self) -> Lookups {
        Lookups(self.messages.clone())
    }
}

/// Asks games what is in them.
#[derive(Clone)]
pub struct Lookups(Sender<Message>);

impl Lookups {
    /// What is at `path`, like `[{"n":"game"},{"n":"Players","k":"service"}]`: an answer with its
    /// `class` and `children`, each with a name `n` and class `c`. Runs our lookup script in the
    /// game the first time.
    pub fn look(
        &self,
        client: &Path,
        path: Value,
    ) -> impl Future<Output = Result<Value>> + Send + use<> {
        let (answer, answered) = bounded(1);
        self.0
            .try_send(Message::Look(client.to_owned(), path, answer))
            .ok();
        async move { answered.recv().await.unwrap_or_else(|_| Err(gone())) }
    }
}

fn gone() -> Error {
    Error::new(ErrorCode::Disconnected, "The client is gone.")
}

type Output = Arc<Mutex<Option<Channel>>>;

/// One question at a time.
type Looking = Arc<smol::lock::Mutex<Option<LookupChannel>>>;

struct LookupChannel {
    channel: Channel,
    answers: Receiver<Value>,
    asked: u32,
}

struct Game {
    client: Arc<Client>,
    profile: String,
    ready: bool,
    session: u64,
    output: Output,
    looking: Looking,
    /// Keeps the output for as long as this game session lasts.
    keep: Option<Task<()>>,
}

struct State {
    directory: Arc<Path>,
    events: Sender<Event>,
    messages: Sender<Message>,
    games: HashMap<PathBuf, Game>,
    reported: Option<Vec<Running>>,
    scan: Option<Task<()>>,
    refresh: bool,
}

impl State {
    async fn run(mut self, inbox: Receiver<Message>) {
        self.scan();
        let mut next_scan = Instant::now() + SCAN;
        loop {
            let message = smol::future::or(async { inbox.recv().await.ok() }, async {
                Timer::at(next_scan).await;
                None
            })
            .await;
            match message {
                None => {
                    next_scan = Instant::now() + SCAN;
                    if self.scan.is_none() {
                        self.scan();
                    }
                }
                Some(Message::Refresh) => {
                    self.refresh = true;
                    if self.scan.is_none() {
                        self.scan();
                    }
                }
                Some(Message::Scanned(clients)) => {
                    self.scan = None;
                    for client in clients {
                        self.add(client);
                    }
                    let asked = std::mem::take(&mut self.refresh);
                    self.report(asked);
                }
                Some(Message::Execute {
                    clients,
                    name,
                    source,
                }) => {
                    for id in clients {
                        self.execute(&id, &name, &source);
                    }
                }
                Some(Message::Run {
                    client,
                    name,
                    source,
                    answer,
                }) => {
                    let sent = self
                        .games
                        .get(&client)
                        .map(|game| game.client.main().execute(source, name));
                    smol::spawn(async move {
                        let result = match sent {
                            Some(sent) => sent.await,
                            None => Err(gone()),
                        };
                        answer.try_send(result).ok();
                    })
                    .detach();
                }
                Some(Message::Place(id, answer)) => {
                    let client = self.games.get(&id).map(|game| game.client.clone());
                    smol::spawn(async move {
                        let result = match client {
                            Some(client) => ask_place(&client).await,
                            None => Err(gone()),
                        };
                        answer.try_send(result).ok();
                    })
                    .detach();
                }
                Some(Message::Look(id, path, answer)) => {
                    let game = self.games.get(&id).filter(|game| game.ready);
                    let game = game.map(|game| (game.client.clone(), game.looking.clone()));
                    smol::spawn(async move {
                        let result = match game {
                            Some((client, looking)) => look(&client, &looking, path).await,
                            None => Err(gone()),
                        };
                        answer.try_send(result).ok();
                    })
                    .detach();
                }
                Some(Message::Main(id, event)) => self.on_main(id, event),
            }
        }
    }

    /// Connects to clients we don't know yet.
    fn scan(&mut self) {
        let known: HashSet<PathBuf> = self.games.keys().cloned().collect();
        let (directory, messages) = (self.directory.clone(), self.messages.clone());
        self.scan = Some(smol::spawn(async move {
            let sockets = smol::unblock(move || discovery::sockets(&directory)).await;
            let mut found = Vec::new();
            let new: Vec<PathBuf> = sockets
                .unwrap_or_else(|error| {
                    log::warn!("looking for clients: {error}");
                    Vec::new()
                })
                .into_iter()
                .filter(|socket| !known.contains(socket))
                .collect();
            for sockets in new.chunks(AT_ONCE) {
                let asked: Vec<_> = sockets
                    .iter()
                    .cloned()
                    .map(|socket| {
                        let messages = messages.clone();
                        smol::spawn(async move {
                            let id = socket.clone();
                            Client::connect(&socket, discovery::TIMEOUT, move |event| {
                                messages.try_send(Message::Main(id.clone(), event)).ok();
                            })
                            .await
                            .ok()
                        })
                    })
                    .collect();
                for client in asked {
                    found.extend(client.await);
                }
            }
            messages.try_send(Message::Scanned(found)).ok();
        }));
    }

    fn add(&mut self, client: Client) {
        if !client.connected() {
            return;
        }
        let id = client.socket_path().to_owned();
        let mut game = Game {
            profile: client.profile().unwrap_or_else(|| "Relapse".into()),
            ready: client.main().ready(),
            session: client.main().session(),
            client: Arc::new(client),
            output: Output::default(),
            looking: Looking::default(),
            keep: None,
        };
        self.follow(&mut game);
        self.games.insert(id, game);
    }

    fn on_main(&mut self, id: PathBuf, event: main_channel::Event) {
        match event {
            main_channel::Event::Status { ready, session } => {
                // One that isn't added yet says so itself once it is.
                let Some(mut game) = self.games.remove(&id) else {
                    return;
                };
                if (game.ready, game.session) != (ready, session) {
                    (game.ready, game.session) = (ready, session);
                    self.follow(&mut game);
                }
                self.games.insert(id, game);
                self.report(false);
            }
            main_channel::Event::Log { level, text } => {
                if let Some(game) = self.games.get(&id) {
                    print(&self.events, &game.profile, &level, text);
                }
            }
            main_channel::Event::Closed(_) => {
                // Not if it's the end of an earlier connection to the same socket.
                if self
                    .games
                    .get(&id)
                    .is_some_and(|game| !game.client.connected())
                {
                    self.games.remove(&id);
                    self.report(false);
                }
            }
        }
    }

    /// A game arrived, reloaded or went away.
    fn follow(&self, game: &mut Game) {
        game.keep = None;
        game.output = Output::default();
        game.looking = Looking::default();
        if game.ready {
            game.keep = Some(smol::spawn(keep_output(
                game.client.clone(),
                game.output.clone(),
                game.profile.clone(),
                self.events.clone(),
            )));
        }
    }

    fn report(&mut self, asked: bool) {
        let mut clients: Vec<Running> = self
            .games
            .iter()
            .map(|(id, game)| Running {
                id: id.clone(),
                profile: game.profile.clone(),
                ready: game.ready,
            })
            .collect();
        clients.sort_by_key(|client| (client.profile.to_lowercase(), client.id.clone()));
        if asked || self.reported.as_ref() != Some(&clients) {
            self.reported = Some(clients.clone());
            self.events.try_send(Event::Clients(clients)).ok();
        }
    }

    fn execute(&self, id: &Path, name: &str, source: &str) {
        let Some(game) = self.games.get(id) else {
            let profile = crate::client::profile(id).unwrap_or_default();
            let result = Err(gone());
            self.events.try_send(Event::Sent { profile, result }).ok();
            return;
        };
        let main = game.client.main();
        let has_output = lock(&game.output).as_ref().is_some_and(Channel::connected);
        // Through the output script, so prints come back and errors say where they happened.
        let sent = if has_output {
            let source = format!(
                "getgenv().{OUTPUT_KEY}.execute({}, {})",
                lua_string(source),
                lua_string(name)
            );
            smol::spawn(main.execute(&source, "relapsegtk-execute.luau"))
        } else {
            smol::spawn(main.execute(source, name))
        };
        let (events, profile) = (self.events.clone(), game.profile.clone());
        smol::spawn(async move {
            let result = sent.await;
            events.try_send(Event::Sent { profile, result }).ok();
        })
        .detach();
    }
}

fn lock(output: &Output) -> std::sync::MutexGuard<'_, Option<Channel>> {
    output.lock().unwrap_or_else(PoisonError::into_inner)
}

fn print(events: &Sender<Event>, profile: &str, level: &str, text: String) {
    events
        .try_send(Event::Output {
            profile: profile.to_owned(),
            level: level.to_owned(),
            text,
        })
        .ok();
}

/// Relapse can take a script and lose it while a game starts, so this keeps sending the output
/// script until its channel answers, and again if the channel goes away.
async fn keep_output(client: Arc<Client>, output: Output, profile: String, events: Sender<Event>) {
    let mut attempt = 0;
    loop {
        match open_output(&client, &profile, &events).await {
            Ok((channel, closed)) => {
                attempt = 0;
                *lock(&output) = Some(channel);
                closed.recv().await.ok();
                *lock(&output) = None;
            }
            // Scripts still run without it.
            Err(error) => log::info!("{profile}: no output yet: {error}"),
        }
        let wait = BACKOFF[attempt.min(BACKOFF.len() - 1)];
        attempt += 1;
        Timer::after(Duration::from_secs(wait)).await;
    }
}

async fn open_output(
    client: &Client,
    profile: &str,
    events: &Sender<Event>,
) -> Result<(Channel, Receiver<()>)> {
    let (closing, closed) = bounded(1);
    let (profile, events) = (profile.to_owned(), events.clone());
    let channel = open_script(
        client,
        (OUTPUT_SCRIPT, "relapsegtk-session.luau"),
        OUTPUT_CHANNEL,
        move |event| match event {
            transport::Event::Message(message) => receive(&message, &profile, &events),
            transport::Event::Closed(_) => {
                closing.try_send(()).ok();
            }
        },
    )
    .await?;
    channel
        .send(&json!({ "op": "configure", "version": 2, "redirect": true }))
        .await?;
    Ok((channel, closed))
}

/// Sends a script and connects to the channel it opens in the game.
async fn open_script(
    client: &Client,
    (source, name): (&str, &str),
    channel: &str,
    on_event: impl FnMut(transport::Event) + Clone + Send + 'static,
) -> Result<Channel> {
    client.main().execute(source, name).await?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let opened = client
            .open_channel(channel, transport::OPEN_TIMEOUT, on_event.clone())
            .await;
        match opened {
            // The script hasn't opened its channel yet.
            Err(error) if error.code == ErrorCode::ChannelRejected && Instant::now() < deadline => {
                Timer::after(Duration::from_millis(250)).await;
            }
            opened => return opened,
        }
    }
}

async fn ask_place(client: &Client) -> Result<Place> {
    let (tell, told) = unbounded();
    let _channel = open_script(
        client,
        (CONSOLE_SCRIPT, "relapsegtk-console.luau"),
        CONSOLE_CHANNEL,
        move |event| {
            if let transport::Event::Message(message) = event
                && message["type"] == "place"
            {
                tell.try_send(message).ok();
            }
        },
    )
    .await?;
    let next = |seconds| {
        let told = &told;
        within(Duration::from_secs(seconds), async move {
            let message = told.recv().await.map_err(|_| gone())?;
            let text = |key: &str| message[key].as_str().map(str::to_owned);
            Ok(text("placeId")
                .zip(text("jobId"))
                .map(|(place, job)| Place {
                    place,
                    job,
                    name: text("name"),
                }))
        })
    };
    let place = next(5)
        .await?
        .ok_or_else(|| Error::new(ErrorCode::NotReady, "It isn't on a server yet."))?;
    if place.name.is_some() {
        return Ok(place);
    }
    // The title comes a moment later.
    match next(3).await {
        Ok(Some(named)) if named.job == place.job => Ok(named),
        _ => Ok(place),
    }
}

async fn look(client: &Client, looking: &Looking, path: Value) -> Result<Value> {
    let mut looking = looking.lock().await;
    if !looking
        .as_ref()
        .is_some_and(|looking| looking.channel.connected())
    {
        let (tell, answers) = unbounded();
        let channel = open_script(
            client,
            (LOOKUP_SCRIPT, "relapse-ide-lookup.luau"),
            LOOKUP_CHANNEL,
            move |event| {
                if let transport::Event::Message(message) = event {
                    tell.try_send(message).ok();
                }
            },
        )
        .await?;
        *looking = Some(LookupChannel {
            channel,
            answers,
            asked: 0,
        });
    }
    let looking = looking.as_mut().ok_or_else(gone)?;
    looking.asked += 1;
    let id = looking.asked;
    looking
        .channel
        .send(&json!({ "op": "resolve", "id": id, "path": path }))
        .await?;
    within(Duration::from_secs(2), async {
        loop {
            let answer = looking.answers.recv().await.map_err(|_| gone())?;
            // Not a late answer to an earlier question.
            if answer["id"].as_f64() == Some(f64::from(id)) {
                return Ok(answer);
            }
        }
    })
    .await
}

fn receive(message: &Value, profile: &str, events: &Sender<Event>) {
    let (Some("output"), Some(entries)) = (message["type"].as_str(), message["entries"].as_array())
    else {
        return;
    };
    for entry in entries {
        if let Some(text) = entry["text"].as_str() {
            let level = entry["level"].as_str().unwrap_or("print");
            print(events, profile, level, text.to_owned());
        }
    }
    if let Some(dropped) = message["dropped"].as_f64().filter(|dropped| *dropped > 0.) {
        let text = format!("{dropped} messages dropped: output arrived too quickly.");
        print(events, profile, "warn", text);
    }
}

/// A quoted Luau string holding exactly `text`.
fn lua_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\0' => quoted.push_str("\\000"),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}
