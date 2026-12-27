// SPDX-License-Identifier: GPL-3.0-or-later
//! The accounts panel above the action bar: where scripts run, and starting, stopping and joining games.

use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use editor::{Editor, EditorEvent};
use fs::{Fs, RemoveOptions};
use gpui::{
    AnyElement, App, AsyncApp, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    MouseButton, MouseDownEvent, Pixels, Point, PromptLevel, SharedString, Subscription, Task,
    TaskExt as _, WeakEntity, Window, div, prelude::*, px,
};
use relapse_sdk::{
    ErrorCode, Folders,
    launcher::{self, join_link},
    link::{Link, Running},
    manage::{self, Locks, Names},
    profiles,
};
use ui::Tooltip;
use util::paths::natural_sort;

use crate::{
    join_target::{Captured, Target, parse_place},
    look::*,
    menu::{HasMenu, Menu},
};

/// Makes the player leave first, so the server doesn't keep a ghost of them.
const LEAVE: &str = "local player = game:GetService(\"Players\").LocalPlayer\n\
                     if player then player:Kick(\"Stopped from Relapse IDE\") end";
const LEAVE_WAIT: Duration = Duration::from_millis(800);
/// How long a launched game may take until Relapse is in it.
const ATTACH_WAIT: Duration = Duration::from_secs(75);
const LOOK_EVERY: Duration = Duration::from_secs(2);
const NOT_RUNNING: &str = "Not running";

pub enum AccountsEvent {
    Say(&'static str, String),
    /// Another choice of where scripts run.
    Ticked,
    Closed,
}

#[derive(Clone, PartialEq)]
struct Account {
    name: String,
    data_dir: PathBuf,
    names: Option<Names>,
    running: bool,
    /// Why its settings can't be read.
    broken: Option<SharedString>,
}

#[derive(Clone, Copy, PartialEq)]
enum Doing {
    Waiting,
    Launching,
    Stopping,
}

enum Purpose {
    New,
    Rename(String),
}

struct Naming {
    purpose: Purpose,
    field: Entity<Editor>,
    error: Option<SharedString>,
    _events: Subscription,
}

pub struct Accounts {
    link: Rc<Link>,
    clients: Vec<Running>,
    /// The accounts that are ticked for scripts, running or not. None until one is clicked:
    /// then it's the first one in a game.
    run_on: Option<Vec<String>>,
    accounts: Vec<Account>,
    /// What ran when the panel opened is listed first. Not updated while it's open: rows must
    /// not move under the mouse.
    first: Vec<String>,
    doing: HashMap<String, Doing>,
    /// Why there is no list.
    trouble: Option<SharedString>,
    /// Goes through the waiting accounts, one after another.
    queue: Option<Task<()>>,
    queue_link: Option<String>,
    open: bool,
    join: Entity<Editor>,
    join_error: Option<SharedString>,
    target: Target,
    naming: Option<Naming>,
    menu: Option<Menu>,
    focus: FocusHandle,
    _look: Task<()>,
}

impl EventEmitter<AccountsEvent> for Accounts {}

impl HasMenu for Accounts {
    fn menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
}

impl Focusable for Accounts {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

type Found = relapse_sdk::Result<Vec<Account>>;

fn read_accounts() -> Found {
    let folders = Folders::from_env()?;
    let locks = Locks::read();
    let mut accounts: Vec<Account> = profiles::names(&folders)?
        .into_iter()
        .filter_map(|name| match profiles::get(&name, &folders) {
            // Only a folder.
            Err(error) if error.code == ErrorCode::Io(ErrorKind::NotFound) => None,
            Ok(profile) => Some(Account {
                name,
                running: locks.running(&profile.data_dir),
                names: manage::names(&profile.data_dir),
                data_dir: profile.data_dir,
                broken: None,
            }),
            Err(error) => Some(Account {
                name,
                data_dir: PathBuf::new(),
                names: None,
                running: false,
                broken: Some(error.to_string().into()),
            }),
        })
        .collect();
    accounts.sort_by(|a, b| natural_sort(&a.name, &b.name));
    Ok(accounts)
}

/// Starts an account and returns once the launcher holds its lock.
fn launch(name: &str, data_dir: &Path, link: Option<&str>) -> Result<(), String> {
    if Locks::read().running(data_dir) {
        return Ok(());
    }
    let log = paths::logs_dir().join(format!("launcher-{name}.log"));
    let launcher = launcher::default_launcher();
    let mut child =
        launcher::launch(&launcher, name, link, Some(&log)).map_err(|error| error.to_string())?;
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !Locks::read().running(data_dir) {
        if let Ok(Some(status)) = child.try_wait() {
            if status.success() {
                return Ok(());
            }
            let said = std::fs::read_to_string(&log).unwrap_or_default();
            let last = said.lines().rfind(|line| !line.trim().is_empty());
            return Err(match last {
                Some(line) => line.trim().chars().take(300).collect(),
                None => format!("the launcher ended with {status}"),
            });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Collects it when it ends.
    std::thread::spawn(move || child.wait());
    Ok(())
}

impl Accounts {
    pub fn new(
        link: Rc<Link>,
        run_on: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let join = text_field("Place ID or game link", 11., window, cx);
        cx.subscribe(&join, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::BufferEdited => this.join_typed(cx),
            EditorEvent::Blurred => this.save_target(cx),
            _ => {}
        })
        .detach();
        let look = cx.spawn(async move |this, cx| {
            loop {
                let accounts = cx.background_spawn(async { read_accounts() }).await;
                if this
                    .update(cx, |this, cx| this.found(accounts, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        });
        Self {
            link,
            clients: Vec::new(),
            run_on,
            accounts: Vec::new(),
            first: Vec::new(),
            doing: HashMap::new(),
            trouble: None,
            queue: None,
            queue_link: None,
            open: false,
            join,
            join_error: None,
            target: Target::default(),
            naming: None,
            menu: None,
            focus: cx.focus_handle(),
            _look: look,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// How many run, and how many there are.
    fn count(&self) -> (usize, usize) {
        let running = self.accounts.iter().filter(|account| account.running);
        (running.count(), self.accounts.len())
    }

    pub fn run_on(&self) -> Option<Vec<String>> {
        self.run_on.clone()
    }

    /// The listed accounts that are ticked.
    fn on(&self) -> Vec<String> {
        let Some(run_on) = &self.run_on else {
            let clients = &self.clients;
            let first = clients.iter().find(|client| client.ready);
            return first
                .or(clients.first())
                .map(|client| client.profile.clone())
                .into_iter()
                .collect();
        };
        let mut names = self.listed();
        names.retain(|name| run_on.contains(name));
        names
    }

    fn tick(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut run_on = self.run_on.take().unwrap_or_else(|| self.on());
        if run_on.iter().any(|on| on == name) {
            run_on.retain(|on| on != name);
        } else {
            run_on.push(name.to_owned());
        }
        self.run_on = Some(run_on);
        cx.emit(AccountsEvent::Ticked);
        cx.notify();
    }

    /// Where a script goes now, and what to say about the accounts that don't get it.
    pub fn targets(&self) -> (Vec<PathBuf>, Option<String>) {
        let on = self.on();
        let clients = on.iter().filter_map(|name| self.client(name));
        let ready: Vec<PathBuf> = clients
            .filter(|client| client.ready)
            .map(|client| client.id.clone())
            .collect();
        // One that is stopped is left out without a word, as long as another one gets it.
        let starting: Vec<&str> = on
            .iter()
            .filter(|name| self.runs(name) && !self.client(name).is_some_and(|client| client.ready))
            .map(String::as_str)
            .collect();
        let missed = match on.as_slice() {
            _ if !starting.is_empty() => {
                format!("Not sent to {}: not in a game yet.", starting.join(", "))
            }
            _ if !ready.is_empty() => return (ready, None),
            [] if self.run_on.is_some() && !self.listed().is_empty() => {
                "No account is picked. Pick where scripts run in the list next to Execute.".into()
            }
            [] => "No account is running. Launch one from the list next to Execute.".into(),
            [name] => {
                format!("{name} isn't running. Launch it, or pick another one next to Execute.")
            }
            names => format!("None of the {} picked accounts is running.", names.len()),
        };
        (ready, Some(missed))
    }

    /// What the button shows: a name, or how many are ticked, and how they are.
    pub fn shown(&self) -> (SharedString, Paint, SharedString) {
        let on = self.on();
        let name = match on.as_slice() {
            [] if self.run_on.is_some() && !self.listed().is_empty() => {
                return ("No account picked".into(), HANDLE, "".into());
            }
            [] => {
                // One that starts is about to be the first.
                let mut accounts = self.accounts.iter();
                let coming = accounts.find(|account| {
                    account.running || self.doing.get(&account.name) == Some(&Doing::Launching)
                });
                match coming {
                    Some(account) => &account.name,
                    None => return ("No account running".into(), HANDLE, "".into()),
                }
            }
            [name] => name,
            names => {
                let states = names.iter().map(|name| self.state(name).0);
                let ready = states.clone().filter(|dot| *dot == READY).count();
                let (dot, state) = match ready {
                    0 if names.iter().any(|name| self.runs(name)) => (WARNING, "Starting".into()),
                    0 => (HANDLE, NOT_RUNNING.into()),
                    ready if ready == names.len() => (READY, "In game".into()),
                    ready => (READY, format!("{ready} in game").into()),
                };
                return (format!("{} accounts", names.len()).into(), dot, state);
            }
        };
        let (dot, state) = self.state(name);
        (name.clone().into(), dot, state.into())
    }

    fn state(&self, name: &str) -> (Paint, &'static str) {
        let client = self.client(name);
        match self.doing.get(name) {
            Some(Doing::Waiting) => (HANDLE, "Waiting"),
            Some(Doing::Launching) => (WARNING, "Launching"),
            Some(Doing::Stopping) => (WARNING, "Stopping"),
            None if client.is_some_and(|client| client.ready) => (READY, "In game"),
            None if self.runs(name) => (WARNING, "Starting"),
            None => (HANDLE, NOT_RUNNING),
        }
    }

    fn account(&self, name: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.name == name)
    }

    fn runs(&self, name: &str) -> bool {
        self.client(name).is_some() || self.account(name).is_some_and(|account| account.running)
    }

    /// The names in the list: every account, and clients that run without a listed one.
    fn listed(&self) -> Vec<String> {
        let clients = self.clients.iter().map(|client| &client.profile);
        let mut names: Vec<String> = self
            .accounts
            .iter()
            .map(|account| &account.name)
            .chain(clients.filter(|name| self.account(name).is_none()))
            .cloned()
            .collect();
        // Stable: the rest stays in order.
        names.sort_by_key(|name| !self.first.contains(name));
        names
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        // RelapseGtk or Lapse may have changed it.
        self.target = Target::load();
        self.show_target(window, cx);
        self.first.clear();
        let mut first = self.listed();
        first.retain(|name| self.runs(name));
        self.first = first;
        self.link.refresh();
        self.look(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.naming = None;
        self.menu = None;
        self.save_target(cx);
        cx.emit(AccountsEvent::Closed);
        cx.notify();
    }

    pub fn set_clients(&mut self, clients: Vec<Running>, cx: &mut Context<Self>) {
        if self.clients != clients {
            self.clients = clients;
            self.look(cx);
            cx.notify();
        }
    }

    fn found(&mut self, found: Found, cx: &mut Context<Self>) {
        let (accounts, trouble) = match found {
            Ok(accounts) => (accounts, None),
            Err(error) => (Vec::new(), Some(error.to_string().into())),
        };
        if (&self.accounts, &self.trouble) != (&accounts, &trouble) {
            (self.accounts, self.trouble) = (accounts, trouble);
            cx.notify();
        }
    }

    /// Looks right away instead of in up to two seconds.
    fn look(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let accounts = cx.background_spawn(async { read_accounts() }).await;
            this.update(cx, |this, cx| this.found(accounts, cx)).ok();
        })
        .detach();
    }

    fn say(&self, level: &'static str, text: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(AccountsEvent::Say(level, text.into()));
    }

    fn client(&self, name: &str) -> Option<&Running> {
        self.clients.iter().find(|client| client.profile == name)
    }

    fn data_dir(&self, name: &str) -> Option<PathBuf> {
        let account = self.account(name)?;
        account.broken.is_none().then(|| account.data_dir.clone())
    }

    fn set_doing(&mut self, name: &str, doing: Option<Doing>, cx: &mut Context<Self>) {
        match doing {
            Some(doing) => self.doing.insert(name.to_owned(), doing),
            None => self.doing.remove(name),
        };
        cx.notify();
    }

    // Where to join

    fn join_typed(&mut self, cx: &mut Context<Self>) {
        let typed = self.join.read(cx).text(cx);
        let (place, job) = parse_place(&typed);
        let job = job.unwrap_or_default();
        // Not while it's being typed: only on launching.
        self.join_error = None;
        if (&place, &job) != (&self.target.manual_place, &self.target.manual_job) {
            (self.target.manual_place, self.target.manual_job) = (place, job);
        }
        cx.notify();
    }

    fn show_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (place, job) = (&self.target.manual_place, &self.target.manual_job);
        let text = match join_link(place, job) {
            Ok(Some(link)) if !job.is_empty() => link,
            _ => place.clone(),
        };
        if self.join.read(cx).text(cx) != text {
            self.join
                .update(cx, |join, cx| join.set_text(text, window, cx));
        }
    }

    fn save_target(&self, cx: &mut Context<Self>) {
        let target = self.target.clone();
        cx.background_spawn(async move { target.save() })
            .detach_and_log_err(cx);
    }

    /// None joins nothing: Roblox opens on its home page.
    fn join_link(&mut self, cx: &mut Context<Self>) -> Result<Option<String>, ()> {
        self.save_target(cx);
        self.target.link().map_err(|error| {
            self.join_error = Some(error.to_string().into());
            cx.notify();
        })
    }

    fn join_server_of(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(client) = self.client(name).filter(|client| client.ready) else {
            return;
        };
        let place = self.link.place(&client.id);
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            let place = place.await;
            this.update(cx, |this, cx| {
                match place {
                    Ok(place) => {
                        this.target.captured = Some(Captured {
                            profile: name,
                            place: place.place,
                            job: place.job,
                            game: place.name,
                        });
                        this.join_error = None;
                        this.save_target(cx);
                    }
                    Err(error) => {
                        this.say("error", format!("Can't tell {name}'s server: {error}"), cx)
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // Starting and stopping

    fn launch(&mut self, name: &str, cx: &mut Context<Self>) {
        let (Some(data_dir), Ok(link)) = (self.data_dir(name), self.join_link(cx)) else {
            return;
        };
        if self.doing.contains_key(name) {
            return;
        }
        self.set_doing(name, Some(Doing::Launching), cx);
        let name = name.to_owned();
        cx.spawn(async move |this, cx| Self::launch_now(&this, &name, data_dir, link, cx).await)
            .detach();
    }

    /// Whether it started. Says why not.
    async fn launch_now(
        this: &WeakEntity<Self>,
        name: &str,
        data_dir: PathBuf,
        link: Option<String>,
        cx: &mut AsyncApp,
    ) -> bool {
        let launched = cx
            .background_spawn({
                let name = name.to_owned();
                async move { launch(&name, &data_dir, link.as_deref()) }
            })
            .await;
        let accounts = cx.background_spawn(async { read_accounts() }).await;
        let started = launched.is_ok();
        this.update(cx, |this, cx| {
            this.set_doing(name, None, cx);
            this.found(accounts, cx);
            if let Err(error) = launched {
                this.say("error", format!("Can't launch {name}: {error}"), cx);
            }
        })
        .is_ok()
            && started
    }

    fn stop(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.doing.get(name) {
            // Only in the queue so far.
            Some(Doing::Waiting) => return self.set_doing(name, None, cx),
            Some(Doing::Stopping) => return,
            _ => {}
        }
        let launching = self.doing.contains_key(name);
        let Some(data_dir) = self.data_dir(name) else {
            return;
        };
        if !launching {
            self.set_doing(name, Some(Doing::Stopping), cx);
        }
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            // The launcher has to be there before it can be stopped.
            while this
                .update(cx, |this, _| {
                    this.doing.get(&name) == Some(&Doing::Launching)
                })
                .unwrap_or_default()
            {
                let wait = Duration::from_millis(50);
                cx.background_executor().timer(wait).await;
            }
            this.update(cx, |this, cx| {
                this.set_doing(&name, Some(Doing::Stopping), cx)
            })
            .ok();
            Self::stop_now(&this, &name, data_dir, cx).await;
        })
        .detach();
    }

    async fn stop_now(
        this: &WeakEntity<Self>,
        name: &str,
        data_dir: PathBuf,
        cx: &mut AsyncApp,
    ) -> bool {
        let leaving = this.update(cx, |this, _| {
            let client = this.client(name).filter(|client| client.ready)?;
            Some(this.link.run(&client.id, "relapse-ide-leave.luau", LEAVE))
        });
        if let Ok(Some(leaving)) = leaving {
            let slow = cx.background_executor().timer(Duration::from_secs(2));
            let slow = async move {
                slow.await;
                false
            };
            if smol::future::or(async { leaving.await.is_ok() }, slow).await {
                cx.background_executor().timer(LEAVE_WAIT).await;
            }
        }
        let stopped = cx
            .background_spawn(async move { manage::stop(&data_dir) })
            .await;
        let accounts = cx.background_spawn(async { read_accounts() }).await;
        let done = stopped.is_ok();
        this.update(cx, |this, cx| {
            this.set_doing(name, None, cx);
            this.found(accounts, cx);
            if let Err(error) = stopped {
                this.say("error", format!("Can't stop {name}: {error}"), cx);
            }
        })
        .is_ok()
            && done
    }

    fn relaunch(&mut self, name: &str, cx: &mut Context<Self>) {
        let (Some(data_dir), Ok(link)) = (self.data_dir(name), self.join_link(cx)) else {
            return;
        };
        if self.doing.contains_key(name) {
            return;
        }
        self.set_doing(name, Some(Doing::Stopping), cx);
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            if Self::stop_now(&this, &name, data_dir.clone(), cx).await {
                this.update(cx, |this, cx| {
                    this.set_doing(&name, Some(Doing::Launching), cx)
                })
                .ok();
                Self::launch_now(&this, &name, data_dir, link, cx).await;
            }
        })
        .detach();
    }

    /// One after another, each once the one before is in the game: started together, Relapse
    /// gets into only a few of them.
    pub fn launch_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(link) = self.join_link(cx) else {
            return;
        };
        if link.is_none() {
            self.join_error = Some("Say which game they should join first.".into());
            window.focus(&self.join.focus_handle(cx), cx);
            cx.notify();
            return;
        }
        self.queue_link = link;
        let names: Vec<String> = self
            .accounts
            .iter()
            .filter(|account| {
                !account.running
                    && account.broken.is_none()
                    && !self.doing.contains_key(&account.name)
            })
            .map(|account| account.name.clone())
            .collect();
        for name in &names {
            self.set_doing(name, Some(Doing::Waiting), cx);
        }
        if self.queue.is_some() || names.is_empty() {
            return;
        }
        self.queue = Some(cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, _| {
                    let name = this.accounts.iter().map(|account| &account.name);
                    let next = name
                        .filter(|name| this.doing.get(*name) == Some(&Doing::Waiting))
                        .next()
                        .cloned();
                    if next.is_none() {
                        // Of accounts that are gone.
                        this.doing.retain(|_, doing| *doing != Doing::Waiting);
                        this.queue = None;
                    }
                    next
                });
                let Ok(Some(name)) = next else { return };
                if Self::launch_in_turn(&this, &name, cx).await.is_err() {
                    return;
                }
            }
        }));
    }

    async fn launch_in_turn(
        this: &WeakEntity<Self>,
        name: &str,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        let (data_dir, link) = this.update(cx, |this, cx| {
            this.set_doing(name, None, cx);
            (this.data_dir(name), this.queue_link.clone())
        })?;
        let Some(data_dir) = data_dir else {
            return Ok(());
        };
        for attempt in 0..2 {
            if attempt > 0 {
                this.update(cx, |this, cx| {
                    this.set_doing(name, Some(Doing::Stopping), cx)
                })?;
                if !Self::stop_now(this, name, data_dir.clone(), cx).await {
                    return Ok(());
                }
            }
            this.update(cx, |this, cx| {
                this.set_doing(name, Some(Doing::Launching), cx)
            })?;
            if !Self::launch_now(this, name, data_dir.clone(), link.clone(), cx).await {
                return Ok(());
            }
            let end = Instant::now() + attach_wait();
            while Instant::now() < end {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let (ready, stopped) = this.update(cx, |this, _| {
                    let account = this.accounts.iter().find(|account| account.name == name);
                    (
                        this.client(name).is_some_and(|client| client.ready),
                        account.is_none_or(|account| !account.running)
                            || this.doing.get(name) == Some(&Doing::Stopping),
                    )
                })?;
                // Stopped by hand, or closed: on to the next one.
                if ready || stopped {
                    return Ok(());
                }
            }
        }
        this.update(cx, |this, cx| {
            this.say("warn", format!("{name} never got into the game."), cx)
        })?;
        Ok(())
    }

    /// Asks first. What still waits is taken out of the queue right away.
    pub fn stop_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.doing.retain(|_, doing| *doing != Doing::Waiting);
        cx.notify();
        let running: Vec<String> = self
            .accounts
            .iter()
            .filter(|account| account.running || self.doing.contains_key(&account.name))
            .map(|account| account.name.clone())
            .collect();
        let question = match running.as_slice() {
            [] => return,
            [name] => format!("Stop {name}?"),
            names => format!("Stop all {} running accounts?", names.len()),
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &question,
            None,
            &["Stop", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                this.update(cx, |this, cx| {
                    for name in &running {
                        this.stop(name, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    // Making, renaming, removing

    fn ask_name(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let field = text_field("Account name", 11., window, cx);
        if let Purpose::Rename(name) = &purpose {
            field.update(cx, |field, cx| {
                field.set_text(name.clone(), window, cx);
                field.select_all(&Default::default(), window, cx);
            });
        }
        let events = cx.subscribe(&field, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::Blurred => {
                this.naming = None;
                cx.notify();
            }
            EditorEvent::BufferEdited => {
                if let Some(naming) = &mut this.naming
                    && naming.error.take().is_some()
                {
                    cx.notify();
                }
            }
            _ => {}
        });
        window.focus(&field.focus_handle(cx), cx);
        self.naming = Some(Naming {
            purpose,
            field,
            error: None,
            _events: events,
        });
        cx.notify();
    }

    fn finish_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = &mut self.naming else {
            return;
        };
        let typed = naming.field.read(cx).text(cx).trim().to_string();
        let done = Folders::from_env().and_then(|folders| match &naming.purpose {
            _ if typed.is_empty() => Ok(()),
            Purpose::New => profiles::create(&typed, &folders).map(|_| ()),
            Purpose::Rename(name) if *name == typed => Ok(()),
            Purpose::Rename(name) => manage::rename(name, &typed, &folders),
        });
        match done {
            Ok(()) => {
                if let Purpose::Rename(name) = &naming.purpose
                    && !typed.is_empty()
                {
                    // It stays ticked, and where it is in the list.
                    let known = self
                        .first
                        .iter_mut()
                        .chain(self.run_on.iter_mut().flatten());
                    known
                        .filter(|known| *known == name)
                        .for_each(|known| known.clone_from(&typed));
                    cx.emit(AccountsEvent::Ticked);
                }
                self.look(cx);
                self.naming = None;
                window.focus(&self.focus, cx);
            }
            Err(error) => naming.error = Some(error.to_string().into()),
        }
        cx.notify();
    }

    fn remove(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Move {name} to the trash?"),
            Some("Its Roblox login and settings go with it. You can still restore them from the trash."),
            &["Move to trash", "Cancel"],
            cx,
        );
        let name = name.to_owned();
        let fs: Arc<dyn Fs> = <dyn Fs>::global(cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let removed = cx.background_spawn({
                let name = name.clone();
                async move {
                    let folders = Folders::from_env()?;
                    manage::remove(&name, &folders, |path| {
                        let options = RemoveOptions {
                            recursive: true,
                            ..Default::default()
                        };
                        smol::block_on(fs.trash(path, options))
                            .map(|_| ())
                            .map_err(|error| relapse_sdk::Error {
                                code: ErrorCode::Invalid,
                                message: format!("{error:#}"),
                            })
                    })
                }
            });
            let removed = removed.await;
            this.update(cx, |this, cx| {
                match removed {
                    Ok(_) => {
                        // A new one with the same name starts without a tick.
                        if let Some(run_on) = &mut this.run_on {
                            run_on.retain(|on| *on != name);
                            cx.emit(AccountsEvent::Ticked);
                        }
                    }
                    Err(error) => this.say("error", format!("Can't remove {name}: {error}"), cx),
                }
                this.look(cx);
            })
            .ok();
        })
        .detach();
    }

    fn row_menu(
        &mut self,
        name: &str,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.account(name) else {
            return;
        };
        if account.broken.is_some() {
            return;
        }
        let running = account.running || self.doing.contains_key(name);
        let ready = self.client(name).is_some_and(|client| client.ready);
        let this = cx.entity().downgrade();
        type Run = fn(&mut Accounts, &str, &mut Window, &mut Context<Accounts>);
        let act = |run: Run| {
            let (this, name) = (this.clone(), name.to_owned());
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| run(this, &name, window, cx))
                    .ok();
            }
        };
        let join = act(|this, name, _, cx| this.join_server_of(name, cx));
        let relaunch = act(|this, name, _, cx| this.relaunch(name, cx));
        let rename = act(|this, name, window, cx| {
            this.ask_name(Purpose::Rename(name.to_owned()), window, cx)
        });
        let remove = act(|this, name, window, cx| this.remove(name, window, cx));
        self.open_menu(at, window, cx, move |menu| {
            if running {
                menu.when(ready, |menu| {
                    menu.entry("Launch the others into its server", None, join)
                })
                .entry("Relaunch", None, relaunch)
            } else {
                menu.entry("Rename", None, rename)
                    .entry("Move to trash", None, remove)
            }
        });
    }

    // Drawing

    fn row(&self, index: usize, name: String, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let runs = self.runs(&name);
        let account = self.account(&name);
        if let Some(naming) = &self.naming
            && matches!(&naming.purpose, Purpose::Rename(old) if *old == name)
        {
            return self.name_box(naming, cx).into_any_element();
        }
        if let Some(error) = account.and_then(|account| account.broken.as_ref())
            && !runs
        {
            return div()
                .id(("broken", index))
                .flex()
                .flex_none()
                .items_center()
                .h(px(34.))
                .pl(px(26.))
                .pr(px(10.))
                .gap(px(6.))
                .child(icon("alert-circle-outline", 11., WARNING).ml(px(-3.)))
                .child(semibold(name, 11., STRONG))
                .child(
                    label("Its settings can't be read", 11., QUIET)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .tooltip(Tooltip::text(error.clone()))
                .into_any_element();
        }
        // One that isn't in the list, or whose settings can't be read, can only be ticked.
        let account = account.filter(|account| account.broken.is_none());
        let known = account.is_some();
        let doing = self.doing.get(&name).copied();
        let (dot, state) = self.state(&name);
        let busy = matches!(doing, Some(Doing::Launching | Doing::Stopping));
        let stops = account.is_some_and(|account| account.running) || doing == Some(Doing::Waiting);
        let username = account
            .and_then(|account| account.names.as_ref())
            .map(|names| names.username.clone())
            .filter(|username| *username != name);
        let group = SharedString::from(format!("account-{index}"));
        let who = SharedString::from(format!("who-{index}"));
        let (menus, dots, acts, ticks) = (name.clone(), name.clone(), name.clone(), name.clone());
        div()
            .id(("account", index))
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .h(px(34.))
            .pr(px(5.))
            .gap(px(6.))
            .rounded(px(5.))
            .hover(|style| style.bg(color(ROW_HOVER)))
            .child(
                div()
                    .id("who")
                    .flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .items_center()
                    .group(who.clone())
                    .pl(px(6.))
                    .gap(px(6.))
                    .cursor_pointer()
                    .tooltip(Tooltip::text(if on {
                        "Execute runs scripts here. Click to leave it out."
                    } else {
                        "Click to run scripts here"
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.tick(&ticks, cx)))
                    // Pink when picked. Otherwise only a faint one under the mouse.
                    .child(div().flex_none().size(px(14.)).child(if on {
                        icon("check", 14., ACCENT).into_any_element()
                    } else {
                        div()
                            .invisible()
                            .group_hover(who, |style| style.visible())
                            .child(icon("check", 14., HANDLE))
                            .into_any_element()
                    }))
                    .child(
                        div()
                            .flex_none()
                            .size(px(5.))
                            .mr(px(3.))
                            .rounded_full()
                            .bg(color(dot)),
                    )
                    .child(semibold(name, 11., STRONG).truncate())
                    .children(
                        username.map(|username| {
                            label(username, 11., QUIET).flex_1().min_w_0().truncate()
                        }),
                    ),
            )
            .when(known, |row| {
                row.child(
                    icon_button(("more", index), "dots-horizontal", 24., 14., NORMAL)
                        .invisible()
                        .group_hover(group, |style| style.visible())
                        .on_click(cx.listener(
                            move |this, event: &gpui::ClickEvent, window, cx| {
                                this.row_menu(&dots, event.position(), window, cx)
                            },
                        )),
                )
            })
            .when(runs || doing.is_some(), |row| {
                row.child(label(state, 11., QUIET).flex_none())
            })
            .child(
                div()
                    .id("act")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(62.))
                    .h(px(24.))
                    .rounded(px(5.))
                    .when(known, |button| {
                        button
                            .border_1()
                            .border_color(color(OUTLINE))
                            .bg(color(RAISED))
                            .when(busy, |button| button.opacity(0.5).cursor_default())
                            .when(!busy, |button| {
                                button
                                    .cursor_pointer()
                                    .hover(|style| style.bg(color(HOVER)))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| match (busy, stops) {
                                (true, _) => {}
                                (_, true) => this.stop(&acts, cx),
                                (_, false) => this.launch(&acts, cx),
                            }))
                            .child(semibold(if stops { "Stop" } else { "Launch" }, 11., NORMAL))
                    }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    // Or the panel would take the keys from the menu.
                    window.prevent_default();
                    this.row_menu(&menus, event.position, window, cx)
                }),
            )
            .into_any_element()
    }

    fn name_box(&self, naming: &Naming, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .key_context("NameBox")
            .on_action(cx.listener(|this, _: &::menu::Confirm, window, cx| {
                cx.stop_propagation();
                this.finish_name(window, cx)
            }))
            .on_action(cx.listener(|this, _: &::menu::Cancel, window, cx| {
                cx.stop_propagation();
                this.naming = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }))
            .flex()
            .flex_col()
            .flex_none()
            .py(px(3.))
            .gap(px(3.))
            .child(field_box(&naming.field, naming.error.is_some()))
            .children(
                naming
                    .error
                    .clone()
                    .map(|error| label(error, 10., ACCENT).whitespace_normal().pl(px(10.))),
            )
    }

    fn join_box(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, all) = self.count();
        let captured = self.target.captured.as_ref().map(|captured| {
            let game = captured
                .game
                .clone()
                .unwrap_or_else(|| format!("Place {}", captured.place));
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .pl(px(10.))
                .pr(px(3.))
                .gap(px(6.))
                .rounded(px(5.))
                .border_1()
                .border_color(color(OUTLINE))
                .bg(color(RAISED))
                .child(
                    semibold(format!("Same server as {}", captured.profile), 11., NORMAL)
                        .flex_none(),
                )
                .child(label(game, 11., QUIET).flex_1().min_w_0().truncate())
                .child(
                    icon_button("forget-server", "close", 20., 12., NORMAL)
                        .tooltip(Tooltip::text("Join something else"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.target.captured = None;
                            this.save_target(cx);
                            cx.notify();
                        })),
                )
                .into_any_element()
        });
        let button = |id: &'static str, icon_name: &str, text: &'static str| {
            flat(id, icon_name, text).px(px(9.))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .px(px(10.))
            .pt(px(9.))
            .pb(px(6.))
            .gap(px(5.))
            .border_t_1()
            .border_color(color(OUTLINE))
            .child(
                label("JOIN", 10., QUIET)
                    .font_weight(gpui::FontWeight::BOLD)
                    .pl(px(4.)),
            )
            .child(captured.unwrap_or_else(|| {
                div()
                    .key_context("NameBox")
                    .on_action(cx.listener(|this, _: &::menu::Confirm, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.focus, cx);
                    }))
                    .child(field_box(&self.join, self.join_error.is_some()))
                    .into_any_element()
            }))
            .children(
                self.join_error
                    .clone()
                    .map(|error| label(error, 10., ACCENT).whitespace_normal().pl(px(4.))),
            )
            .child(
                div()
                    .flex()
                    .mx(px(-6.))
                    .justify_between()
                    .when(all > 0, |buttons| {
                        buttons
                            .child(button("launch-all", "play", "Launch all").on_click(
                                cx.listener(|this, _, window, cx| this.launch_all(window, cx)),
                            ))
                            .child(button("stop-all", "stop", "Stop all").on_click(
                                cx.listener(|this, _, window, cx| this.stop_all(window, cx)),
                            ))
                    }),
            )
    }
}

fn attach_wait() -> Duration {
    // Tests can't wait that long.
    std::env::var("RELAPSE_IDE_ATTACH_WAIT")
        .ok()
        .and_then(|seconds| seconds.parse().ok())
        .map_or(ATTACH_WAIT, Duration::from_secs)
}

fn field_box(field: &Entity<Editor>, wrong: bool) -> impl IntoElement + use<> {
    div()
        .flex()
        .items_center()
        .h(px(28.))
        .px(px(9.))
        .rounded(px(5.))
        .border_1()
        .border_color(color(if wrong { ACCENT_LINE } else { OUTLINE }))
        .bg(color(EDITOR))
        .child(div().flex_1().min_w_0().child(field.clone()))
}

impl Render for Accounts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (running, all) = self.count();
        let new = self
            .naming
            .as_ref()
            .filter(|naming| matches!(naming.purpose, Purpose::New))
            .map(|naming| self.name_box(naming, cx).into_any_element());
        let on = self.on();
        let rows: Vec<_> = self
            .listed()
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let on = on.contains(&name);
                self.row(index, name, on, cx)
            })
            .collect();
        let empty = self.trouble.is_some() || rows.is_empty() && new.is_none();
        div()
            .id("accounts-panel")
            .key_context("Accounts")
            .track_focus(&self.focus)
            .occlude()
            .on_action(cx.listener(|this, _: &::menu::Cancel, _, cx| {
                cx.stop_propagation();
                this.close(cx);
            }))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // Its menu reaches over the edge.
                if this.menu.is_none() {
                    this.close(cx);
                }
            }))
            .flex()
            .flex_col()
            .w(px(360.))
            .max_h(px(460.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(POPUP))
            .shadow_lg()
            .font_family(UI_FONT)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(38.))
                    .pl(px(14.))
                    .pr(px(7.))
                    .gap(px(7.))
                    .child(semibold("Accounts", 12., STRONG))
                    .child(label(
                        match (all, running) {
                            (0, _) => String::new(),
                            (_, 0) => "None running".into(),
                            (all, running) => format!("{running} of {all} running"),
                        },
                        11.,
                        QUIET,
                    ))
                    .child(div().flex_1())
                    .child(
                        icon_button("new-account", "plus", 24., 16., NORMAL)
                            .tooltip(Tooltip::text("New account"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_name(Purpose::New, window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .id("account-rows")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(5.))
                    .pb(px(6.))
                    .children(new)
                    .children(rows)
                    .when(empty, |list| {
                        let text = self.trouble.clone().unwrap_or_else(|| {
                            "No accounts yet. Make one with +, then launch it and sign in on \
                             Roblox's own screen."
                                .into()
                        });
                        list.child(
                            label(text, 11., QUIET)
                                .whitespace_normal()
                                .px(px(9.))
                                .py(px(6.)),
                        )
                    }),
            )
            .child(self.join_box(cx))
            .children(self.menu.as_ref().map(Menu::element))
    }
}
