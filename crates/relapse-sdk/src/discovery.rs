// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds running clients by their sockets in /tmp.

use std::{
    fs, io,
    os::unix::fs::{FileTypeExt as _, MetadataExt as _},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{Client, ClientInfo, Error, Result, client};

pub const DIRECTORY: &str = "/tmp";
pub const TIMEOUT: Duration = Duration::from_secs(1);
/// How many are asked at the same time.
pub const AT_ONCE: usize = 4;

/// The sockets that look like Relapse's and belong to this user. Some may be left from clients
/// that have ended.
pub fn sockets(directory: &Path) -> Result<Vec<PathBuf>> {
    if !directory.is_absolute() {
        return Err(Error::invalid(
            "Discovery directory must be an absolute path.",
        ));
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::file(directory, error)),
    };
    let user = unsafe { libc::getuid() };
    let mut sockets: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.ends_with("relapse.sock") || client::profile(path).is_some())
        .filter(|path| {
            fs::symlink_metadata(path)
                .is_ok_and(|file| file.file_type().is_socket() && file.uid() == user)
        })
        .collect();
    sockets.sort();
    Ok(sockets)
}

/// The clients that answer.
pub async fn list_clients(directory: &Path, timeout: Duration) -> Result<Vec<ClientInfo>> {
    let mut found = Vec::new();
    for sockets in sockets(directory)?.chunks(AT_ONCE) {
        let asked: Vec<_> = sockets
            .iter()
            .cloned()
            .map(|socket| {
                smol::spawn(async move {
                    let client = Client::connect(&socket, timeout, |_| {}).await.ok()?;
                    Some(client.info())
                })
            })
            .collect();
        for client in asked {
            found.extend(client.await);
        }
    }
    Ok(found)
}
