// SPDX-License-Identifier: GPL-3.0-or-later
//! What survives a restart: open tabs with their unsaved text, recents, sizes.

use std::{io::Write as _, path::PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub tabs: Vec<SavedTab>,
    /// Which tab each pane shows. Two entries when split.
    pub panes: Vec<usize>,
    pub recents: Vec<PathBuf>,
    pub favourites: Vec<PathBuf>,
    pub open_folders: Vec<PathBuf>,
    /// The folder in the sidebar. None is the scripts folder.
    pub folder: Option<PathBuf>,
    pub last_folders: Vec<PathBuf>,
    /// The accounts scripts run on. None until one is ticked or unticked.
    pub run_on: Option<Vec<String>>,
    pub window: (f32, f32),
    pub maximized: bool,
    pub sidebar: f32,
    pub output: f32,
    /// The left pane's share of the width.
    pub split: f32,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedTab {
    pub path: Option<PathBuf>,
    /// Text that isn't in the file.
    pub unsaved: Option<String>,
    /// When the file was last written, as far as the unsaved text knows.
    pub written: Option<(u64, u32)>,
    pub cursor: (u32, u32),
    pub scroll: f64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            panes: Vec::new(),
            recents: Vec::new(),
            favourites: Vec::new(),
            open_folders: Vec::new(),
            folder: None,
            last_folders: Vec::new(),
            run_on: None,
            window: (1560., 1051.),
            maximized: false,
            sidebar: 233.,
            output: 165.,
            split: 0.5,
        }
    }
}

fn file() -> PathBuf {
    paths::state_dir().join("session.json")
}

impl State {
    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(file()) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|error| {
            // It may hold unsaved text, so it's kept.
            let kept = file().with_extension("unreadable.json");
            log::error!("session: {error}; kept as {}", kept.display());
            std::fs::rename(file(), kept).ok();
            Self::default()
        })
    }

    pub fn save(&self) -> anyhow::Result<()> {
        write_whole(&file(), &serde_json::to_string(self)?)
    }
}

/// Replaces a file in one step, so a crash never leaves half of it. Only for our own files:
/// it breaks hard links.
pub fn write_whole(path: &std::path::Path, text: &str) -> anyhow::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = path.with_extension("part");
    let mut file = std::fs::File::create(&part)?;
    file.write_all(text.as_bytes())?;
    file.sync_data()?;
    std::fs::rename(part, path)?;
    Ok(())
}
