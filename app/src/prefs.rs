// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's settings: a small file of our own, laid over assets/settings.json.

use std::{path::PathBuf, sync::Arc};

use gpui::{App, BorrowAppContext as _, Global, WindowAppearance};
use language::LanguageRegistry;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use settings::SettingsStore;
use theme::{GlobalTheme, SystemAppearance};

use crate::{assets, look::set_dark, state::write_whole};

pub const FONT_SIZES: std::ops::RangeInclusive<u32> = 9..=28;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub look: Look,
    pub font_size: u32,
    pub word_wrap: bool,
    pub minimap: bool,
    pub pinned_lines: bool,
    pub cursor_blink: bool,
    pub problems: bool,
    pub suggestions: bool,
    /// Suggests what is in the running game.
    pub from_game: bool,
    pub scripts: Option<PathBuf>,
    /// Shows Home when there is nothing else to show.
    pub home: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            look: Look::System,
            font_size: 13,
            word_wrap: false,
            minimap: true,
            pinned_lines: true,
            cursor_blink: true,
            problems: true,
            suggestions: true,
            from_game: true,
            scripts: None,
            home: true,
        }
    }
}

impl Global for Prefs {}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    System,
    Light,
    Dark,
}

/// Keeps the parts that aren't told by the theme itself in step with it.
pub fn watch_theme(languages: Arc<LanguageRegistry>, cx: &mut App) {
    let follow = move |cx: &mut App| {
        let theme = GlobalTheme::theme(cx).clone();
        set_dark(!theme.appearance().is_light());
        languages.set_theme(theme);
    };
    follow(cx);
    cx.observe_global::<GlobalTheme>(follow).detach();
}

/// The desktop switched between light and dark.
pub fn follow_system(appearance: WindowAppearance, cx: &mut App) {
    *SystemAppearance::global_mut(cx) = SystemAppearance(appearance.into());
    theme_settings::reload_theme(cx);
}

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
    settings["theme"] = json!({
        "mode": prefs.look,
        "light": "Relapse Light",
        "dark": "Relapse Dark",
    });
    // Liberation Mono is as wide at 11.92 as the usual code fonts are at 13.
    settings["buffer_font_size"] = json!(f64::from(prefs.font_size) * 11.92 / 13.);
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
