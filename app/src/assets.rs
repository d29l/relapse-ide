// SPDX-License-Identifier: GPL-3.0-or-later
//! Our own fonts, icons and theme, in front of the ones copied from Zed.

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "assets"]
#[exclude = "*.txt"]
struct Own;

pub struct Assets;

const PREFIX: &str = "ide/";
/// Our icons, for parts copied from Zed: those only take paths that start with `icons/`.
pub const ICONS: &str = "icons/ide/";

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match path.strip_prefix(PREFIX) {
            Some(own) => Ok(Own::get(own).map(|file| file.data)),
            None => match path.strip_prefix(ICONS) {
                Some(icon) => Ok(Own::get(&format!("icons/{icon}")).map(|file| file.data)),
                None => assets::Assets.load(path),
            },
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        assets::Assets.list(path)
    }
}

pub fn text(path: &str) -> String {
    let file = Own::get(path).unwrap_or_else(|| panic!("missing asset {path}"));
    String::from_utf8(file.data.into_owned()).expect("text assets are UTF-8")
}

pub fn load_fonts(cx: &App) -> anyhow::Result<()> {
    assets::Assets.load_fonts(cx)?;
    let own = Own::iter()
        .filter(|path| path.ends_with(".ttf"))
        .filter_map(|path| Some(Own::get(&path)?.data))
        .collect();
    cx.text_system().add_fonts(own)
}
