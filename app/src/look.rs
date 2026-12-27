// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours and small parts, measured from reference/main.png.

use std::path::{Path, PathBuf};

use editor::Editor;
use gpui::{
    AppContext as _, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement,
    ParentElement as _, Pixels, SharedString, Stateful, Styled as _, Svg, TextStyleRefinement,
    Window, div, prelude::*, px, relative, rgb, svg,
};

pub const UI_FONT: &str = "Relapse Sans";

pub const WHITE: u32 = 0xffffff;
pub const BAR: u32 = 0xf3f6fa;
pub const RAISED: u32 = 0xf9fbfd;
pub const EDITOR: u32 = 0xf7f9fc;
pub const HOVER: u32 = 0xeef2f7;

pub const LINE: u32 = 0xf0f2f6;
pub const BAR_LINE: u32 = 0xeaedf3;
pub const OUTLINE: u32 = 0xe4e9ef;
pub const SOFT_OUTLINE: u32 = 0xeaeef3;
pub const TICK: u32 = 0xd9e0e8;

pub const STRONG: u32 = 0x1e2632;
pub const NORMAL: u32 = 0x556274;
pub const QUIET: u32 = 0x8a96a8;
pub const HANDLE: u32 = 0xbbc5d1;

pub const ACCENT: u32 = 0xd95c74;
pub const ACCENT_LINE: u32 = 0xe48c9e;
pub const ACCENT_TINT: u32 = 0xfdf1f3;
pub const WARNING: u32 = 0xbf8803;
pub const READY: u32 = 0x39b980;

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn icon(name: &str, size: f32, hex: u32) -> Svg {
    svg()
        .path(SharedString::from(format!("ide/icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color(hex))
}

/// One line of text at an exact size.
pub fn label(text: impl Into<SharedString>, size: f32, hex: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.4).round()))
        .text_color(color(hex))
        .whitespace_nowrap()
        .child(text.into())
}

pub fn semibold(text: impl Into<SharedString>, size: f32, hex: u32) -> Div {
    label(text, size, hex).font_weight(FontWeight::SEMIBOLD)
}

/// The short upright line between groups.
pub fn tick(height: f32) -> Div {
    div().w(px(1.)).h(px(height)).flex_none().bg(color(TICK))
}

/// A flat button: icon and text, tinted under the mouse.
pub fn flat(id: impl Into<ElementId>, icon_name: &str, text: &'static str) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|style| style.bg(color(HOVER)))
        .child(icon(icon_name, 13., NORMAL))
        .child(label(text, 12., NORMAL))
}

/// A square button with only an icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon_name: &str,
    side: f32,
    size: f32,
    hex: u32,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(color(HOVER)))
        .child(icon(icon_name, size, hex))
}

pub fn space(width: impl Into<Pixels>) -> impl IntoElement {
    div().flex_none().w(width.into())
}

/// A one-line text box without a frame of its own.
pub fn text_field<T>(
    placeholder: &str,
    size: f32,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Entity<Editor> {
    cx.new(|cx| {
        let mut editor = Editor::single_line(window, cx);
        editor.set_placeholder_text(placeholder, window, cx);
        editor.set_text_style_refinement(TextStyleRefinement {
            font_family: Some(UI_FONT.into()),
            font_size: Some(px(size).into()),
            line_height: Some(relative(1.4)),
            color: Some(color(STRONG)),
            ..Default::default()
        });
        editor
    })
}

/// Said by parts of the window that only have their look so far.
pub const NOT_YET: &str = "Not built yet";

/// With `~` for the home folder.
pub fn short_path(path: &Path) -> PathBuf {
    match path.strip_prefix(paths::home_dir()) {
        Ok(rest) => Path::new("~").join(rest),
        Err(_) => path.to_path_buf(),
    }
}
