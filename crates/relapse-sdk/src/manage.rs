// SPDX-License-Identifier: GPL-3.0-or-later
//! What the official SDK can't do: tell whether an account runs, stop it, rename it, remove it.
//!
//! The launcher holds an exclusive lock on `<data folder>/.lock` for as long as the game runs.

use std::{
    fs::{self, File},
    os::{
        fd::AsRawFd as _,
        unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _},
    },
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::json;

use crate::{
    Error, Folders, Result,
    configuration::{self, private_dir},
    profiles::{self, NAME_RULE, valid_name},
};

const STOP_WAIT: Duration = Duration::from_secs(3);

/// The locks held on this computer. Reading them never takes one, so it can't get in the way of
/// a launcher that is just starting.
pub struct Locks(Vec<(i32, u64)>);

impl Locks {
    pub fn read() -> Self {
        let locks = fs::read_to_string("/proc/locks").unwrap_or_default();
        // "60: FLOCK  ADVISORY  WRITE 149220 00:23:12160288 0 EOF"; waiting ones have "->".
        Self(
            locks
                .lines()
                .filter_map(|line| {
                    let part: Vec<&str> = line.split_whitespace().collect();
                    let (&[_, "FLOCK", _, "WRITE", process, file], _) = part.split_first_chunk()?
                    else {
                        return None;
                    };
                    Some((
                        process.parse().ok()?,
                        file.rsplit(':').next()?.parse().ok()?,
                    ))
                })
                .collect(),
        )
    }

    fn on(&self, data_dir: &Path) -> Vec<i32> {
        let Ok(file) = fs::metadata(data_dir.join(".lock")) else {
            return Vec::new();
        };
        self.0
            .iter()
            .filter(|(_, inode)| *inode == file.ino())
            .map(|(process, _)| *process)
            .collect()
    }

    pub fn running(&self, data_dir: &Path) -> bool {
        !self.on(data_dir).is_empty()
    }

    /// The launcher. The file's number alone isn't enough to be sure, and its device can't be
    /// compared (on btrfs /proc/locks names another one), so the process must have it open.
    fn holder(&self, data_dir: &Path) -> Option<i32> {
        let lock = fs::metadata(data_dir.join(".lock")).ok()?;
        self.on(data_dir).into_iter().find(|process| {
            fs::read_dir(format!("/proc/{process}/fd"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|file| {
                    fs::metadata(file.path())
                        .is_ok_and(|file| file.dev() == lock.dev() && file.ino() == lock.ino())
                })
        })
    }
}

/// A process and when it started, so that a reused number is never mistaken for it.
#[derive(Clone, Copy, PartialEq)]
struct Process {
    id: i32,
    parent: i32,
    started: u64,
}

impl Process {
    /// None once it has ended, also when nobody collected it yet.
    fn read(id: i32) -> Option<Self> {
        let stat = fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
        let mut parts = stat[stat.rfind(')')? + 1..].split_whitespace();
        if matches!(parts.next()?, "Z" | "X") {
            return None;
        }
        Some(Self {
            id,
            parent: parts.next()?.parse().ok()?,
            started: parts.nth(17)?.parse().ok()?,
        })
    }

    fn alive(&self) -> bool {
        Self::read(self.id).is_some_and(|now| now.started == self.started)
    }
}

/// `root` and everything it started.
fn tree(root: i32) -> Vec<Process> {
    let all: Vec<Process> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Process::read(entry.file_name().to_str()?.parse().ok()?))
        .collect();
    let mut tree: Vec<Process> = all.iter().filter(|one| one.id == root).copied().collect();
    let mut next = 0;
    while let Some(parent) = tree.get(next).copied() {
        tree.extend(all.iter().filter(|one| one.parent == parent.id));
        next += 1;
    }
    tree
}

/// Ends the launcher and everything it started, by force after 3 seconds. Blocks meanwhile.
pub fn stop(data_dir: &Path) -> Result<()> {
    let locks = Locks::read();
    if !locks.running(data_dir) {
        return Ok(());
    }
    let holder = locks
        .holder(data_dir)
        .ok_or_else(|| Error::invalid("Can't tell which process it is. Close its window."))?;
    let tree = tree(holder);
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        for process in tree.iter().filter(|process| process.alive()) {
            unsafe { libc::kill(process.id, signal) };
        }
        let end = Instant::now() + STOP_WAIT;
        while Instant::now() < end {
            if !tree.iter().any(Process::alive) && !Locks::read().running(data_dir) {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    Err(Error::invalid("It did not stop. Close its window."))
}

/// Takes the launcher's lock, so nothing can start the account until the file is dropped.
fn hold(data_dir: &Path) -> Result<File> {
    private_dir(data_dir)?;
    let path = data_dir.join(".lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path)
        .map_err(|error| Error::file(&path, error))?;
    // A process that this program is just starting can have our last lock for a few milliseconds.
    for _ in 0..10 {
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(file);
        }
        thread::sleep(Duration::from_millis(30));
    }
    Err(Error::invalid("Stop it first."))
}

fn move_to(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(|error| Error::file(from, error))
}

/// Gives a stopped account another name. Its data folder comes along, unless the config names
/// one elsewhere.
pub fn rename(name: &str, to: &str, folders: &Folders) -> Result<()> {
    if !valid_name(to) {
        return Err(Error::invalid(NAME_RULE));
    }
    let profile = profiles::get(name, folders)?;
    let (old_config, new_config) = (
        folders.config.join("profiles").join(name),
        folders.config.join("profiles").join(to),
    );
    let (old_data, new_data) = (folders.default_data_dir(name), folders.default_data_dir(to));
    if [&new_config, &new_data]
        .iter()
        .any(|path| fs::symlink_metadata(path).is_ok())
    {
        return Err(Error::invalid(format!("{to} already exists.")));
    }
    let _lock = hold(&profile.data_dir)?;
    move_to(&old_config, &new_config)?;
    if profile.data_dir == old_data {
        let moved = move_to(&old_data, &new_data).and_then(|()| {
            let mut own = configuration::read_profile(to, folders)?;
            if own.contains_key("dataDir") {
                own.insert("dataDir".into(), json!(new_data));
                configuration::write_profile(to, &own, folders)
                    .inspect_err(|_| drop(move_to(&new_data, &old_data)))?;
            }
            Ok(())
        });
        if let Err(error) = moved {
            move_to(&new_config, &old_config)?;
            return Err(error);
        }
    }
    follow_default(name, to, folders)
}

/// If it was the default account, it stays that. Only the name changes in the file, so comments
/// and layout stay.
fn follow_default(name: &str, to: &str, folders: &Folders) -> Result<()> {
    let default = configuration::read_global(folders)?;
    if default.get("defaultProfile").and_then(|it| it.as_str()) != Some(name) {
        return Ok(());
    }
    let path = folders.global_file();
    let text = fs::read_to_string(&path).map_err(|error| Error::file(&path, error))?;
    let changed = text
        .match_indices("\"defaultProfile\"")
        .find_map(|(at, key)| {
            let (before, rest) = text.split_at(at + key.len());
            let value = rest.trim_start().strip_prefix(':')?.trim_start();
            let after = value.strip_prefix(&format!("\"{name}\""))?;
            let between = &rest[..rest.len() - value.len()];
            Some(format!("{before}{between}\"{to}\"{after}"))
        });
    match changed {
        Some(text) => configuration::write_whole(&path, text.as_bytes()),
        None => Ok(()),
    }
}

/// Removes a stopped account with `trash`, which must keep things restorable.
pub fn remove(name: &str, folders: &Folders, trash: impl Fn(&Path) -> Result<()>) -> Result<()> {
    let profile = profiles::get(name, folders)?;
    let config = folders.config.join("profiles").join(name);
    let mut parts: Vec<PathBuf> = Vec::new();
    if profile.data_dir.exists() {
        let _lock = hold(&profile.data_dir)?;
        // The game's file system leaves a folder nobody may open, which can't go to the trash.
        let work = profile.data_dir.join("state/assets-work/work");
        if let Ok(folder) = fs::symlink_metadata(&work)
            && folder.is_dir()
            && folder.mode() & 0o700 != 0o700
        {
            let mode = fs::Permissions::from_mode(folder.mode() & 0o7777 | 0o700);
            fs::set_permissions(&work, mode).map_err(|error| Error::file(&work, error))?;
        }
        parts.push(profile.data_dir);
    }
    // Last: without it the rest would no longer show up as an account.
    parts.push(config);
    parts.iter().try_for_each(|part| trash(part))
}

/// The Roblox name of an account, once it has logged in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Names {
    pub username: String,
    pub display_name: String,
}

/// Takes only the names from the account file. The login in it is skipped.
pub fn names(data_dir: &Path) -> Option<Names> {
    let file = fs::read(data_dir.join("account.json")).ok()?;
    let names: Names = serde_json::from_slice(&file).ok()?;
    (!names.username.is_empty()).then_some(names)
}
