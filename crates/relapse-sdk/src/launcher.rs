// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts a game through relapse-launcher.

use std::{
    env,
    fs::File,
    os::unix::process::CommandExt as _,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

use crate::{Error, Result, configuration, profiles::valid_name};

/// `~/.local/bin/relapse-launcher`.
pub fn default_launcher() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".local/bin/relapse-launcher")
}

/// The link that joins a place, or one server of it. None for no place.
pub fn join_link(place: &str, job: &str) -> Result<Option<String>> {
    let (place, job) = (place.trim(), job.trim());
    if place.is_empty() {
        return if job.is_empty() {
            Ok(None)
        } else {
            Err(Error::invalid("A server needs a place ID."))
        };
    }
    let id = place
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| place.parse::<i64>().ok())
        .flatten()
        .filter(|id| *id > 0)
        .ok_or_else(|| Error::invalid("A place ID is a number, like 606849621."))?;
    if job.is_empty() {
        return Ok(Some(format!("roblox://placeId={id}")));
    }
    let groups: Vec<usize> = job.split('-').map(str::len).collect();
    let digits = job
        .bytes()
        .all(|byte| byte == b'-' || byte.is_ascii_hexdigit());
    if groups != [8, 4, 4, 4, 12] || !digits {
        return Err(Error::invalid("The server's ID isn't valid."));
    }
    Ok(Some(format!("roblox://placeId={id}&gameInstanceId={job}")))
}

/// Returns once the launcher runs, long before the game is ready. It has its own session, so it
/// stays when this program ends. Somebody has to wait for the child. With `log`, what it says is
/// kept in that file.
pub fn launch(
    launcher: &Path,
    profile: &str,
    link: Option<&str>,
    log: Option<&Path>,
) -> Result<Child> {
    if !valid_name(profile) {
        return Err(Error::invalid("Invalid profile name."));
    }
    let mut command = Command::new(launcher);
    command.args(["--profile", profile, "--no-launch-ui"]);
    if let Some(link) = link {
        command.args(["--", link]);
    }
    for variable in ["LD_PRELOAD", "LD_AUDIT", "LD_LIBRARY_PATH"] {
        command.env_remove(variable);
    }
    let (out, errors) = match log {
        Some(log) => {
            if let Some(folder) = log.parent() {
                configuration::private_dir(folder)?;
            }
            let failed = |error| Error::file(log, error);
            let file = File::create(log).map_err(failed)?;
            (file.try_clone().map_err(failed)?.into(), file.into())
        }
        None => (Stdio::null(), Stdio::null()),
    };
    command.stdin(Stdio::null()).stdout(out).stderr(errors);
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command
        .spawn()
        .map_err(|error| Error::file(launcher, error))
}
