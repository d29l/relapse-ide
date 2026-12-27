// SPDX-License-Identifier: GPL-3.0-or-later
//! `@main`: tells whether a game is there, takes scripts and brings Relapse's own log.

use std::{
    collections::HashMap,
    future::Future,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde_json::{Value, json};
use smol::channel::{Sender, bounded};

use crate::{
    Error, ErrorCode, Result,
    transport::{self, Transport, integer, within},
};

const EXECUTE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PENDING: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub pid: u64,
    /// Older executors say "default" here even for a named profile: see `Client::profile`.
    pub profile: String,
}

#[derive(Debug)]
pub enum Event {
    /// A game arrived, reloaded (another session) or went away.
    Status {
        ready: bool,
        session: u64,
    },
    Log {
        level: String,
        text: String,
    },
    /// Always the last event.
    Closed(Option<Error>),
}

enum Message {
    Hello(Hello, bool, u64),
    Status(bool, u64),
    ExecResult(u64, Result<()>),
    Log(String, String),
    Error(String),
}

#[derive(Default)]
struct State {
    hello: Option<Hello>,
    ready: bool,
    session: u64,
    last_id: u64,
    /// Scripts Relapse hasn't answered yet, also those nobody waits for anymore.
    pending: HashMap<u64, Sender<Result<()>>>,
}

impl State {
    fn fail_pending(&mut self, error: Error) {
        for (_, waiting) in self.pending.drain() {
            waiting.try_send(Err(error.clone())).ok();
        }
    }
}

/// Closes when dropped.
pub struct MainChannel {
    transport: Transport,
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MainChannel {
    /// Connects and waits for the hello, which may say that no game is ready yet.
    pub async fn connect(
        socket: &Path,
        timeout: Duration,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> Result<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let (greet, greeted) = bounded::<Result<()>>(1);
        within(timeout, async {
            let transport = Transport::open(socket, "@main", Duration::ZERO, {
                let state = state.clone();
                move |event| {
                    match event {
                        transport::Event::Message(message) => match receive(&message, &state)? {
                            Received::Hello => {
                                greet.try_send(Ok(())).ok();
                            }
                            Received::Event(event) => on_event(event),
                            Received::Nothing => {}
                        },
                        transport::Event::Closed(error) => {
                            let reason = error.clone().unwrap_or_else(|| {
                                Error::new(ErrorCode::Disconnected, "Main channel closed.")
                            });
                            greet.try_send(Err(reason.clone())).ok();
                            {
                                let mut state = lock(&state);
                                state.ready = false;
                                state.fail_pending(reason);
                            }
                            on_event(Event::Closed(error));
                        }
                    }
                    Ok(())
                }
            })
            .await?;
            greeted
                .recv()
                .await
                .unwrap_or_else(|_| Err(Error::new(ErrorCode::Disconnected, "Channel closed.")))?;
            Ok(Self {
                transport,
                state: state.clone(),
            })
        })
        .await
    }

    pub fn socket_path(&self) -> &Path {
        self.transport.socket_path()
    }

    pub fn connected(&self) -> bool {
        self.transport.connected()
    }

    pub fn hello(&self) -> Hello {
        // `connect` only returns once it's there.
        lock(&self.state).hello.clone().unwrap_or_else(|| Hello {
            pid: 0,
            profile: String::new(),
        })
    }

    pub fn ready(&self) -> bool {
        self.connected() && lock(&self.state).ready
    }

    pub fn session(&self) -> u64 {
        lock(&self.state).session
    }

    /// Queues the script right away, so scripts arrive in the order of the calls. The future
    /// ends when Relapse took it, which is no proof that it ran. Dropping it doesn't take the
    /// script back.
    pub fn execute(
        &self,
        source: &str,
        name: &str,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let sent = self.submit(source, name);
        let state = self.state.clone();
        async move {
            let (id, written, answer) = sent?;
            within(EXECUTE_TIMEOUT, async {
                if let Err(error) = written.await {
                    lock(&state).pending.remove(&id);
                    // Why the channel closed says more than that it did.
                    return answer.try_recv().unwrap_or(Err(error));
                }
                answer.recv().await.unwrap_or_else(|_| {
                    Err(Error::new(ErrorCode::Disconnected, "Main channel closed."))
                })
            })
            .await
        }
    }

    #[allow(clippy::type_complexity)]
    fn submit(
        &self,
        source: &str,
        name: &str,
    ) -> Result<(
        u64,
        impl Future<Output = Result<()>> + Send + use<>,
        smol::channel::Receiver<Result<()>>,
    )> {
        if name.len() > 255 {
            return Err(Error::invalid(
                "The name of a script can have at most 255 bytes.",
            ));
        }
        let mut state = lock(&self.state);
        if !self.connected() {
            return Err(Error::new(
                ErrorCode::Disconnected,
                "Main channel is closed.",
            ));
        }
        if !state.ready {
            return Err(Error::new(ErrorCode::NotReady, "Executor is not ready."));
        }
        if state.pending.len() >= MAX_PENDING {
            return Err(Error::new(
                ErrorCode::Backpressure,
                "Too many pending executions.",
            ));
        }
        state.last_id += 1;
        let id = state.last_id;
        let (result, answer) = bounded(1);
        state.pending.insert(id, result);
        let written = self.transport.send(&json!({
            "op": "execute",
            "script_id": id,
            "session": state.session,
            "source": source,
            "name": name,
        }));
        Ok((id, written, answer))
    }
}

enum Received {
    Hello,
    Event(Event),
    Nothing,
}

fn receive(message: &Value, state: &Mutex<State>) -> Result<Received> {
    let wrong = || Error::new(ErrorCode::ProtocolError, "Invalid @main message.");
    let message = parse(message).ok_or_else(wrong)?;
    let mut state = lock(state);
    if state.hello.is_some() == matches!(message, Message::Hello(..)) {
        return Err(wrong());
    }
    Ok(match message {
        Message::Hello(hello, ready, session) => {
            state.hello = Some(hello);
            (state.ready, state.session) = (ready, session);
            Received::Hello
        }
        Message::Status(ready, session) => {
            if !ready || session != state.session {
                state.fail_pending(Error::new(
                    ErrorCode::SessionChanged,
                    "Executor session changed before acknowledgement.",
                ));
            }
            (state.ready, state.session) = (ready, session);
            Received::Event(Event::Status { ready, session })
        }
        Message::ExecResult(id, result) => {
            if let Some(waiting) = state.pending.remove(&id) {
                waiting.try_send(result).ok();
            }
            Received::Nothing
        }
        Message::Log(level, text) => Received::Event(Event::Log { level, text }),
        Message::Error(detail) => return Err(Error::new(ErrorCode::ProtocolError, detail)),
    })
}

fn parse(message: &Value) -> Option<Message> {
    let text = |key: &str| message[key].as_str().map(str::to_owned);
    let game = || {
        let ready = message["ready"].as_bool()?;
        Some((ready, integer(&message["session"], u64::from(ready))?))
    };
    Some(match message["type"].as_str()? {
        "hello" => {
            let (ready, session) = game()?;
            let hello = Hello {
                pid: integer(&message["pid"], 1)?,
                profile: text("profile")?,
            };
            Message::Hello(hello, ready, session)
        }
        "status" => {
            let (ready, session) = game()?;
            Message::Status(ready, session)
        }
        "exec_result" => {
            let id = integer(&message["script_id"], 1)?;
            let detail = match message.get("detail") {
                Some(detail) => Some(detail.as_str()?.to_owned()),
                None => None,
            };
            let result = match message["phase"].as_str()? {
                "submitted" => Ok(()),
                "error" => Err(Error::new(
                    ErrorCode::ExecutionFailed,
                    detail.unwrap_or_else(|| "Execution rejected.".into()),
                )),
                _ => return None,
            };
            Message::ExecResult(id, result)
        }
        "log" => Message::Log(text("level")?, text("text")?),
        "error" => Message::Error(text("detail")?),
        _ => return None,
    })
}
