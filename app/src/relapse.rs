// SPDX-License-Identifier: GPL-3.0-or-later
//! The link to Relapse: starts `helper/` (the official SDK, in Node) and talks to it in
//! JSON lines. See helper/src/main.ts for the messages.

use std::{
    io::{BufRead as _, BufReader, Write as _},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
};

use anyhow::Context as _;
use serde::Deserialize;
use serde_json::json;
use smol::channel::{Receiver, Sender, unbounded};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub profile: String,
    pub ready: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    Clients {
        clients: Vec<Client>,
    },
    /// `ok` means Relapse took the script, not that it ran.
    Result {
        profile: String,
        ok: bool,
        detail: Option<String>,
    },
    Output {
        profile: String,
        level: String,
        text: String,
    },
    #[serde(skip)]
    Stopped(String),
}

pub struct Link {
    requests: Sender<String>,
    next_id: u64,
}

impl Link {
    pub fn start() -> (Self, Receiver<Event>) {
        let (events_tx, events) = unbounded();
        let (requests, requests_rx) = unbounded::<String>();
        thread::spawn(move || {
            let reason = match run(requests_rx, &events_tx) {
                Ok(()) => "The Relapse helper stopped. Restart the app to connect again.".into(),
                Err(error) => format!("Can't connect to Relapse: {error:#}"),
            };
            events_tx.try_send(Event::Stopped(reason)).ok();
        });
        (
            Self {
                requests,
                next_id: 1,
            },
            events,
        )
    }

    fn send(&self, message: serde_json::Value) {
        self.requests.try_send(message.to_string()).ok();
    }

    pub fn refresh(&self) {
        self.send(json!({ "op": "refresh" }));
    }

    pub fn execute(&mut self, clients: &[String], name: &str, source: &str) {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "op": "execute", "id": id, "clients": clients, "name": name, "source": source }));
    }
}

/// `RELAPSE_IDE_HELPER`, or `helper/` in a folder above the program.
fn helper_script() -> anyhow::Result<PathBuf> {
    if let Some(path) = std::env::var_os("RELAPSE_IDE_HELPER") {
        return Ok(path.into());
    }
    let program = std::env::current_exe()?.canonicalize()?;
    program
        .ancestors()
        .map(|folder| folder.join("helper/src/main.ts"))
        .find(|path| path.is_file())
        .context("its helper folder is missing")
}

fn run(requests: Receiver<String>, events: &Sender<Event>) -> anyhow::Result<()> {
    let mut child = Command::new("node")
        .arg(helper_script()?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Node.js 22.18 or newer is needed")?;
    let mut stdin = child.stdin.take().context("no stdin")?;
    let stdout = child.stdout.take().context("no stdout")?;
    // Ends when the app does: the helper sees its stdin close.
    thread::spawn(move || {
        while let Ok(line) = requests.recv_blocking() {
            if writeln!(stdin, "{line}")
                .and_then(|()| stdin.flush())
                .is_err()
            {
                break;
            }
        }
    });
    for line in BufReader::new(stdout).lines() {
        match serde_json::from_str(&line?) {
            Ok(event) => {
                if events.try_send(event).is_err() {
                    break;
                }
            }
            Err(error) => log::error!("helper message: {error}"),
        }
    }
    child.wait()?;
    Ok(())
}
