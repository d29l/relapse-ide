// SPDX-License-Identifier: GPL-3.0-or-later
//! A channel that a script opened in the game with `RelapseChannel.new`.

use std::{future::Future, path::Path, time::Duration};

use serde_json::Value;

use crate::{
    Error, Result,
    transport::{Closer, Event, Transport},
};

/// Closes when dropped.
pub struct Channel {
    transport: Transport,
    name: String,
}

impl Channel {
    pub async fn connect(
        socket: &Path,
        name: &str,
        timeout: Duration,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> Result<Self> {
        if name.starts_with('@') {
            return Err(Error::invalid(
                "Channel names starting with @ are reserved. Use MainChannel for @main.",
            ));
        }
        Ok(Self {
            transport: Transport::open(socket, name, timeout, move |event| {
                on_event(event);
                Ok(())
            })
            .await?,
            name: name.to_owned(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn connected(&self) -> bool {
        self.transport.connected()
    }

    /// Queued right away; the future ends once it's written.
    pub fn send(&self, message: &Value) -> impl Future<Output = Result<()>> + Send + use<> {
        self.transport.send(message)
    }

    pub(crate) fn closer(&self) -> Closer {
        self.transport.closer()
    }
}
