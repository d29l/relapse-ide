// SPDX-License-Identifier: GPL-3.0-or-later
//! One window: a second start hands its files to the first and ends, so two windows never
//! save over each other's open tabs.

use std::{
    io::{Read as _, Write as _},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    thread,
};

use smol::channel::{Receiver, unbounded};

/// `None` when another window took the files.
pub fn claim(files: &[PathBuf]) -> Option<Receiver<Vec<PathBuf>>> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| paths::state_dir().clone());
    let socket = folder.join("relapse-ide.sock");
    if let Ok(mut first) = UnixStream::connect(&socket) {
        let sent = serde_json::to_vec(files).is_ok_and(|message| first.write_all(&message).is_ok());
        if sent {
            return None;
        }
    }
    let (sender, receiver) = unbounded();
    // Nobody answered, so a socket that is still there is left over from a crash.
    std::fs::remove_file(&socket).ok();
    match UnixListener::bind(&socket) {
        Ok(listener) => {
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut message = String::new();
                    let read = stream.take(1 << 20).read_to_string(&mut message);
                    if let (Ok(_), Ok(files)) = (read, serde_json::from_str(&message))
                        && sender.send_blocking(files).is_err()
                    {
                        break;
                    }
                }
            });
        }
        Err(error) => log::error!("{}: {error}", socket.display()),
    }
    Some(receiver)
}
