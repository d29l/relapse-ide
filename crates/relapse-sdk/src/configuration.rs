// SPDX-License-Identifier: GPL-3.0-or-later
//! Relapse's config files: `~/.config/relapse/config.json` and one per profile.

use std::{
    collections::BTreeMap,
    env, fs, io,
    io::Write as _,
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Map, Value};

use crate::{Error, Result, profiles::valid_name};

pub type Object = Map<String, Value>;

const MAX_BYTES: usize = 1024 * 1024;

/// Where Relapse keeps its things.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    /// Usually `~/.config/relapse`.
    pub config: PathBuf,
    /// Usually `~/.local/share/relapse`.
    pub data: PathBuf,
}

impl Folders {
    pub fn from_env() -> Result<Self> {
        let folder = |variable: &str, fallback: &str| {
            let root = match env::var_os(variable).filter(|value| !value.is_empty()) {
                Some(root) => PathBuf::from(root),
                None => PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(fallback),
            };
            if !root.is_absolute() {
                return Err(Error::invalid(format!(
                    "{variable} or HOME must be an absolute path."
                )));
            }
            Ok(root.join("relapse"))
        };
        Ok(Self {
            config: folder("XDG_CONFIG_HOME", ".config")?,
            data: folder("XDG_DATA_HOME", ".local/share")?,
        })
    }

    pub fn global_file(&self) -> PathBuf {
        self.config.join("config.json")
    }

    pub fn profile_file(&self, name: &str) -> Result<PathBuf> {
        if !valid_name(name) {
            return Err(Error::invalid("Invalid profile name."));
        }
        Ok(self.config.join("profiles").join(name).join("config.json"))
    }

    pub fn default_data_dir(&self, name: &str) -> PathBuf {
        self.data.join("profiles").join(name)
    }
}

/// A profile's settings together with the global ones, as the launcher sees them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub profile: String,
    pub data_dir: PathBuf,
    pub workspace: PathBuf,
    pub autoexec: PathBuf,
    pub autolaunch: Option<Vec<String>>,
    pub environment: BTreeMap<String, String>,
}

/// Turns comments into spaces.
fn strip_comments(text: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let end = match (text[at], text.get(at + 1)) {
            (b'"', _) => {
                let mut end = at + 1;
                while end < text.len() && text[end] != b'"' {
                    end += if text[end] == b'\\' { 2 } else { 1 };
                }
                let end = (end + 1).min(text.len());
                result.extend(&text[at..end]);
                at = end;
                continue;
            }
            (b'/', Some(b'/')) => text[at..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(text.len(), |length| at + length),
            (b'/', Some(b'*')) => text[at + 2..]
                .windows(2)
                .position(|pair| pair == b"*/")
                .map_or(text.len(), |length| at + 2 + length + 2),
            (byte, _) => {
                result.push(byte);
                at += 1;
                continue;
            }
        };
        result.extend(
            text[at..end]
                .iter()
                .map(|byte| if *byte == b'\n' { b'\n' } else { b' ' }),
        );
        at = end;
    }
    result
}

/// Empty when there is no such file.
fn read_object(path: &Path) -> Result<Object> {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Object::new()),
        Err(error) => return Err(Error::file(path, error)),
    };
    let wrong = |problem: &str| Error::invalid(format!("{}: {problem}", path.display()));
    if text.len() > MAX_BYTES || text.contains(&0) || std::str::from_utf8(&text).is_err() {
        return Err(wrong(
            "Configuration must be UTF-8 JSON smaller than 1 MiB.",
        ));
    }
    match serde_json::from_slice(&strip_comments(&text)) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(wrong("Relapse configuration must be a JSON object.")),
        Err(error) => Err(wrong(&error.to_string())),
    }
}

pub(crate) fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| Error::file(path, error))
}

/// Replaces the file in one step, readable only by its owner.
pub(crate) fn write_whole(path: &Path, text: &[u8]) -> Result<()> {
    if let Some(folder) = path.parent() {
        private_dir(folder)?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let temporary = PathBuf::from(format!(
        "{}.tmp.{}.{}",
        path.display(),
        std::process::id(),
        now.as_nanos()
    ));
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(text)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    written.map_err(|error| {
        fs::remove_file(&temporary).ok();
        Error::file(path, error)
    })
}

fn write_object(path: &Path, object: &Object) -> Result<()> {
    let mut text = serde_json::to_vec_pretty(object)
        .map_err(|error| Error::invalid(format!("{}: {error}", path.display())))?;
    text.push(b'\n');
    write_whole(path, &text)
}

fn checked_path(object: &Object, key: &str, shown: &str) -> Result<Option<PathBuf>> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::String(path)) if Path::new(path).is_absolute() => Ok(Some(path.into())),
        Some(_) => Err(Error::invalid(format!("{shown} must be an absolute path."))),
    }
}

fn autolaunch(object: &Object) -> Result<Option<Vec<String>>> {
    let wrong = || Error::invalid("autolaunch must be null or a nonempty string array.");
    match object.get("autolaunch") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(command)) => {
            let command: Vec<String> = command
                .iter()
                .map(|word| word.as_str().map(str::to_owned).ok_or_else(wrong))
                .collect::<Result<_>>()?;
            if command.first().is_none_or(String::is_empty) {
                return Err(wrong());
            }
            Ok(Some(command))
        }
        Some(_) => Err(wrong()),
    }
}

fn overrides(profile: &Object) -> Result<Object> {
    match profile.get("override") {
        None => Ok(Object::new()),
        Some(Value::Object(overrides)) => Ok(overrides.clone()),
        Some(_) => Err(Error::invalid("Profile override must be an object.")),
    }
}

pub fn read_global(folders: &Folders) -> Result<Object> {
    read_object(&folders.global_file())
}

pub fn read_profile(name: &str, folders: &Folders) -> Result<Object> {
    read_object(&folders.profile_file(name)?)
}

pub fn write_global(configuration: &Object, folders: &Folders) -> Result<()> {
    if let Some(name) = configuration.get("defaultProfile")
        && !name.as_str().is_some_and(valid_name)
    {
        return Err(Error::invalid(
            "defaultProfile must be a valid profile name.",
        ));
    }
    checked_path(configuration, "workspace", "workspace")?;
    checked_path(configuration, "autoexec", "autoexec")?;
    autolaunch(configuration)?;
    write_object(&folders.global_file(), configuration)
}

pub fn write_profile(name: &str, configuration: &Object, folders: &Folders) -> Result<()> {
    let file = folders.profile_file(name)?;
    checked_path(configuration, "dataDir", "dataDir")?;
    let overrides = overrides(configuration)?;
    checked_path(&overrides, "workspace", "override.workspace")?;
    checked_path(&overrides, "autoexec", "override.autoexec")?;
    autolaunch(&overrides)?;
    write_object(&file, configuration)
}

fn merge(target: &mut Object, overrides: Object) {
    for (key, value) in overrides {
        match (target.get_mut(&key), value) {
            (Some(Value::Object(current)), Value::Object(value)) => merge(current, value),
            (_, value) => {
                target.insert(key, value);
            }
        }
    }
}

fn environment_name(path: &str) -> Result<String> {
    let name: Option<String> = path
        .chars()
        .map(|character| match character {
            '.' | '-' | '_' => Some('_'),
            _ => character
                .is_ascii_alphanumeric()
                .then(|| character.to_ascii_uppercase()),
        })
        .collect();
    name.map(|name| format!("RELAPSE_{name}")).ok_or_else(|| {
        Error::invalid(format!(
            "Executor configuration key has unsupported characters: {path}"
        ))
    })
}

fn flatten(object: &Object, prefix: &str, into: &mut BTreeMap<String, String>) -> Result<()> {
    for (key, value) in object {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        let text = match value {
            Value::Object(object) => {
                flatten(object, &path, into)?;
                continue;
            }
            Value::Bool(value) => u8::from(*value).to_string(),
            Value::String(value) => value.clone(),
            // Rust writes 2.0 where Node writes 2.
            Value::Number(value) => match value.as_f64() {
                Some(float) if value.is_f64() && float.fract() == 0. && float.abs() < 1e21 => {
                    format!("{float:.0}")
                }
                _ => value.to_string(),
            },
            Value::Null | Value::Array(_) => {
                return Err(Error::invalid(format!(
                    "Executor configuration values must be scalar: {path}"
                )));
            }
        };
        into.insert(environment_name(&path)?, text);
    }
    Ok(())
}

/// Without a profile: the default one.
pub fn resolve(profile: Option<&str>, folders: &Folders) -> Result<Resolved> {
    let mut merged = read_global(folders)?;
    let default = merged.shift_remove("defaultProfile");
    let profile = match (profile.filter(|name| !name.is_empty()), &default) {
        (Some(profile), _) => profile,
        (None, None) => "Default",
        (None, Some(Value::String(profile))) => profile,
        (None, Some(_)) => return Err(Error::invalid("defaultProfile must be a string.")),
    };
    let own = read_profile(profile, folders)?;
    merge(&mut merged, overrides(&own)?);
    let data_dir = checked_path(&own, "dataDir", "dataDir")?
        .unwrap_or_else(|| folders.default_data_dir(profile));
    let workspace = checked_path(&merged, "workspace", "workspace")?
        .unwrap_or_else(|| folders.data.join("workspace"));
    let autoexec = checked_path(&merged, "autoexec", "autoexec")?
        .unwrap_or_else(|| folders.config.join("autoexec"));
    let autolaunch = autolaunch(&merged)?;
    for key in [
        "defaultProfile",
        "workspace",
        "autoexec",
        "dataDir",
        "autolaunch",
    ] {
        merged.shift_remove(key);
    }
    let mut environment = BTreeMap::new();
    flatten(&merged, "", &mut environment)?;
    Ok(Resolved {
        profile: profile.to_owned(),
        data_dir,
        workspace,
        autoexec,
        autolaunch,
        environment,
    })
}
