// SPDX-License-Identifier: GPL-3.0-or-later
//! Accounts. Relapse calls them profiles: a config file and a data folder each.

use std::{fs, io, os::unix::fs::DirBuilderExt as _, path::PathBuf};

use serde_json::json;

use crate::{
    Error, ErrorCode, Folders, Result,
    configuration::{self, Object},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileInfo {
    pub name: String,
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfilePaths {
    pub data_dir: PathBuf,
    pub state: PathBuf,
    pub cookies: PathBuf,
    pub config_file: PathBuf,
}

pub const NAME_RULE: &str = "Use 1 to 64 letters, digits, dots, underscores or hyphens.";

pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

pub fn paths(name: &str, folders: &Folders) -> Result<ProfilePaths> {
    let data_dir = configuration::resolve(Some(name), folders)?.data_dir;
    let state = data_dir.join("state");
    Ok(ProfilePaths {
        cookies: state.join("app/data/sober/cookies"),
        state,
        data_dir,
        config_file: folders.profile_file(name)?,
    })
}

pub fn get(name: &str, folders: &Folders) -> Result<ProfileInfo> {
    let config_file = folders.profile_file(name)?;
    let file =
        fs::symlink_metadata(&config_file).map_err(|error| Error::file(&config_file, error))?;
    if !file.is_file() {
        return Err(Error::invalid(
            "Profile configuration must be a regular file.",
        ));
    }
    Ok(ProfileInfo {
        name: name.to_owned(),
        data_dir: configuration::resolve(Some(name), folders)?.data_dir,
        config_file,
    })
}

/// The folders with a valid name; `get` tells whether there's a profile in it.
pub fn names(folders: &Folders) -> Result<Vec<String>> {
    let root = folders.config.join("profiles");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::file(&root, error)),
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| valid_name(name))
        .collect();
    names.sort();
    Ok(names)
}

pub fn list(folders: &Folders) -> Result<Vec<ProfileInfo>> {
    let mut found = Vec::new();
    for name in names(folders)? {
        match get(&name, folders) {
            Ok(profile) => found.push(profile),
            Err(error) if error.code == ErrorCode::Io(io::ErrorKind::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(found)
}

pub fn create(name: &str, folders: &Folders) -> Result<ProfileInfo> {
    if !valid_name(name) {
        return Err(Error::invalid(NAME_RULE));
    }
    let config_file = folders.profile_file(name)?;
    if fs::symlink_metadata(&config_file).is_ok() {
        return Err(Error::invalid(format!("{name} already exists.")));
    }
    let root = folders.data.join("profiles");
    configuration::private_dir(&root)?;
    if !fs::symlink_metadata(&root).is_ok_and(|folder| folder.is_dir()) {
        return Err(Error::invalid("Profiles directory must not be a symlink."));
    }
    let data_dir = root.join(name);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&data_dir)
        .map_err(|error| Error::file(&data_dir, error))?;
    let mut configuration = Object::new();
    configuration.insert("dataDir".into(), json!(data_dir));
    configuration.insert("override".into(), json!({}));
    configuration::write_profile(name, &configuration, folders)?;
    Ok(ProfileInfo {
        name: name.to_owned(),
        data_dir,
        config_file,
    })
}
