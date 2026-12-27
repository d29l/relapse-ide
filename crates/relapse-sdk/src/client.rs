// SPDX-License-Identifier: GPL-3.0-or-later
//! One running Relapse client.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use crate::{
    Channel, Error, ErrorCode, MainChannel, Result, main_channel, profiles::valid_name, transport,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientInfo {
    pub socket: PathBuf,
    /// From the socket's name; None for an unnamed client.
    pub profile: Option<String>,
    pub pid: u64,
    pub ready: bool,
    pub session: u64,
}

/// Closes when dropped, and the channels opened through it with it.
pub struct Client {
    main: MainChannel,
    channels: Arc<Mutex<Vec<transport::Closer>>>,
}

fn close_all(channels: &Mutex<Vec<transport::Closer>>) {
    let mut channels = channels.lock().unwrap_or_else(PoisonError::into_inner);
    for channel in channels.drain(..) {
        channel.close(None);
    }
}

impl Client {
    pub async fn connect(
        socket: &Path,
        timeout: Duration,
        mut on_event: impl FnMut(main_channel::Event) + Send + 'static,
    ) -> Result<Self> {
        let channels = Arc::new(Mutex::new(Vec::new()));
        let main = MainChannel::connect(socket, timeout, {
            let channels = channels.clone();
            move |event| {
                if matches!(event, main_channel::Event::Closed(_)) {
                    close_all(&channels);
                }
                on_event(event);
            }
        })
        .await?;
        Ok(Self { main, channels })
    }

    pub fn main(&self) -> &MainChannel {
        &self.main
    }

    pub fn socket_path(&self) -> &Path {
        self.main.socket_path()
    }

    pub fn connected(&self) -> bool {
        self.main.connected()
    }

    pub fn profile(&self) -> Option<String> {
        profile(self.socket_path())
    }

    pub fn info(&self) -> ClientInfo {
        ClientInfo {
            socket: self.socket_path().to_owned(),
            profile: self.profile(),
            pid: self.main.hello().pid,
            ready: self.main.ready(),
            session: self.main.session(),
        }
    }

    pub async fn open_channel(
        &self,
        name: &str,
        timeout: Duration,
        on_event: impl FnMut(transport::Event) + Send + 'static,
    ) -> Result<Channel> {
        let gone = || Error::new(ErrorCode::Disconnected, "Client is disconnected.");
        if !self.connected() {
            return Err(gone());
        }
        let channel = Channel::connect(self.socket_path(), name, timeout, on_event).await?;
        let mut channels = self.channels.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.connected() {
            return Err(gone());
        }
        channels.retain(|channel| !channel.is_closed());
        channels.push(channel.closer());
        Ok(channel)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        close_all(&self.channels);
    }
}

/// The profile in a socket's name, `relapse-<profile>.sock`.
pub(crate) fn profile(socket: &Path) -> Option<String> {
    let name = socket.file_name()?.to_str()?;
    let name = name.strip_prefix("relapse-")?.strip_suffix(".sock")?;
    valid_name(name).then(|| name.to_owned())
}
