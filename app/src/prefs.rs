// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's settings: a small file of our own, laid over assets/settings.json.

use std::path::PathBuf;

use gpui::{App, BorrowAppContext as _, Global};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use settings::SettingsStore;

use crate::{assets, state::write_whole};

pub const FONT_SIZES: std::ops::RangeInclusive<u32> = 9..=28;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub font_size: u32,
    pub word_wrap: bool,
    pub minimap: bool,
    pub pinned_lines: bool,
    pub cursor_blink: bool,
    pub problems: bool,
    pub scripts: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            font_size: 13,
            word_wrap: false,
            minimap: true,
            pinned_lines: true,
            cursor_blink: true,
            problems: true,
            scripts: None,
        }
    }
}

impl Global for Prefs {}

fn file() -> PathBuf {
    paths::config_dir().join("settings.json")
}

pub fn load(cx: &mut App) {
    let prefs = match std::fs::read_to_string(file()) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            log::error!("{}: {error}", file().display());
            Prefs::default()
        }),
        Err(_) => Prefs::default(),
    };
    apply(&prefs, cx);
    cx.set_global(prefs);
}

pub fn change(cx: &mut App, edit: impl FnOnce(&mut Prefs)) -> anyhow::Result<()> {
    let mut prefs = cx.global::<Prefs>().clone();
    edit(&mut prefs);
    prefs.font_size = prefs
        .font_size
        .clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
    apply(&prefs, cx);
    let text = serde_json::to_string_pretty(&prefs)?;
    cx.set_global(prefs);
    write_whole(&file(), &text)
}

fn apply(prefs: &Prefs, cx: &mut App) {
    let mut settings: Value =
        serde_json::from_str(&assets::text("settings.json")).expect("built-in settings are JSON");
    settings["buffer_font_size"] = json!(prefs.font_size);
    settings["soft_wrap"] = json!(if prefs.word_wrap {
        "editor_width"
    } else {
        "none"
    });
    settings["minimap"]["show"] = json!(if prefs.minimap { "always" } else { "never" });
    settings["sticky_scroll"]["enabled"] = json!(prefs.pinned_lines);
    settings["cursor_blink"] = json!(prefs.cursor_blink);
    let result = cx.update_global(|store: &mut SettingsStore, cx| {
        store.set_user_settings(&settings.to_string(), cx)
    });
    if let Some(error) = result.parse_error() {
        log::error!("settings: {error}");
    }
}

pub fn scripts_folder(cx: &App) -> PathBuf {
    if let Some(folder) = std::env::var_os("RELAPSE_IDE_SCRIPTS") {
        return folder.into();
    }
    cx.global::<Prefs>()
        .scripts
        .clone()
        .unwrap_or_else(|| paths::home_dir().join(".config/relapse/scripts"))
}
