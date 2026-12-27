// SPDX-License-Identifier: GPL-3.0-or-later
//! Which game launched accounts join. Kept in RelapseGtk's own file, which Lapse uses too, so
//! all of them launch into the same one.

use std::{collections::HashMap, path::PathBuf};

use relapse_sdk::{Result, launcher::join_link};

use crate::state::write_whole;

#[derive(Clone, Default, PartialEq)]
pub struct Target {
    pub manual_place: String,
    pub manual_job: String,
    /// The server of a running account. It goes before the other two.
    pub captured: Option<Captured>,
}

#[derive(Clone, PartialEq)]
pub struct Captured {
    pub profile: String,
    pub place: String,
    pub job: String,
    pub game: Option<String>,
}

fn file() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| paths::home_dir().join(".local/state"))
        .join("relapsegtk/join-target.ini")
}

impl Target {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(file()).unwrap_or_default();
        let mut values = HashMap::new();
        let mut in_join = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_join = line == "[Join]";
            } else if in_join && let Some((key, value)) = line.split_once('=') {
                values.insert(key.trim(), unescape(value.trim()));
            }
        }
        let mut take = |key: &str| values.remove(key).unwrap_or_default();
        let captured = Captured {
            profile: take("profile"),
            place: take("place"),
            job: take("job"),
            game: Some(take("game")).filter(|game| !game.is_empty()),
        };
        let whole = [&captured.profile, &captured.place, &captured.job]
            .iter()
            .all(|value| !value.is_empty());
        Self {
            manual_place: take("manual-place"),
            manual_job: take("manual-job"),
            captured: whole.then_some(captured),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        if *self == Self::load() {
            return Ok(());
        }
        let mut lines = vec![
            ("manual-place", self.manual_place.as_str()),
            ("manual-job", &self.manual_job),
        ];
        if let Some(captured) = &self.captured {
            lines.extend([
                ("place", captured.place.as_str()),
                ("job", &captured.job),
                ("profile", &captured.profile),
                ("game", captured.game.as_deref().unwrap_or_default()),
            ]);
        }
        let mut text = String::from("[Join]\n");
        for (key, value) in lines {
            text += &format!("{key}={}\n", escape(value));
        }
        write_whole(&file(), &text)
    }

    pub fn link(&self) -> Result<Option<String>> {
        match &self.captured {
            Some(captured) => join_link(&captured.place, &captured.job),
            None => join_link(&self.manual_place, &self.manual_job),
        }
    }
}

/// A place ID, or a link to a game or to one server of it. Anything else stays as typed.
pub fn parse_place(text: &str) -> (String, Option<String>) {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let after = |key: &str, wanted: fn(char) -> bool| {
        let start = lower.find(key)? + key.len();
        let found: String = text[start..].chars().take_while(|c| wanted(*c)).collect();
        (!found.is_empty()).then_some(found)
    };
    let digit = |c: char| c.is_ascii_digit();
    match after("placeid=", digit).or_else(|| after("/games/", digit)) {
        Some(place) => {
            let server = |c: char| c.is_ascii_hexdigit() || c == '-';
            (place, after("gameinstanceid=", server))
        }
        None => (text.to_owned(), None),
    }
}

/// As GLib's key files have it.
fn escape(value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('\n', "\\n");
    match value.strip_prefix(' ') {
        Some(rest) => format!("\\s{rest}"),
        None => value,
    }
}

fn unescape(value: &str) -> String {
    let mut result = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        result.push(match character {
            '\\' => match characters.next() {
                Some('n') => '\n',
                Some('s') => ' ',
                Some('t') => '\t',
                Some('r') => '\r',
                Some(other) => other,
                None => break,
            },
            other => other,
        });
    }
    result
}
