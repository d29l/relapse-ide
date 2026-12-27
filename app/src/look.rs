// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours and small parts. The light look is measured from reference/main.png.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use editor::Editor;
use gpui::{
    AppContext as _, Context, Div, ElementId, Entity, FontWeight, Hsla, IntoElement,
    ParentElement as _, Pixels, SharedString, Stateful, Styled as _, Svg, TextStyleRefinement,
    Window, div, prelude::*, px, relative, rgb, svg,
};

pub const UI_FONT: &str = "Open Sans";

/// A colour of the window, in the light and in the dark look.
#[derive(Clone, Copy, PartialEq)]
pub struct Paint {
    light: u32,
    dark: u32,
}

const fn paint(light: u32, dark: u32) -> Paint {
    Paint { light, dark }
}

/// The title bar, sidebar and output.
pub const PANEL: Paint = paint(0xffffff, 0x121212);
/// Tabs, breadcrumbs and status lines.
pub const BAR: Paint = paint(0xf3f6fa, 0x181818);
pub const EDITOR: Paint = paint(0xf7f9fc, 0x151515);
/// Buttons and boxes.
pub const RAISED: Paint = paint(0xf9fbfd, 0x1d1d1d);
/// Menus and dialogs.
pub const POPUP: Paint = paint(0xffffff, 0x1c1c1c);
pub const HOVER: Paint = paint(0xeef2f7, 0x272727);
/// Rows of a list.
pub const ROW_HOVER: Paint = paint(0xf7f9fc, 0x1c1c1c);

pub const LINE: Paint = paint(0xf0f2f6, 0x212121);
pub const BAR_LINE: Paint = paint(0xeaedf3, 0x262626);
pub const TITLE_LINE: Paint = paint(0xf0f2f5, 0x212121);
pub const SIDEBAR_LINE: Paint = paint(0xeff3f7, 0x212121);
pub const SECTION_LINE: Paint = paint(0xf1f3f6, 0x212121);
pub const OUTPUT_LINE: Paint = paint(0xecf0f4, 0x242424);
pub const SPLIT_LINE: Paint = paint(0xebe5ec, 0x2a2a2a);
pub const OUTLINE: Paint = paint(0xe4e9ef, 0x2e2e2e);
pub const TICK: Paint = paint(0xd9e0e8, 0x353535);

pub const STRONG: Paint = paint(0x1e2632, 0xededed);
pub const NORMAL: Paint = paint(0x556274, 0xb4b4b4);
pub const QUIET: Paint = paint(0x8a96a8, 0x808080);
pub const HANDLE: Paint = paint(0xbbc5d1, 0x4d4d4d);
pub const KNOB: Paint = paint(0xffffff, 0xffffff);

pub const ACCENT: Paint = paint(0xd95c74, 0xe56f87);
pub const ACCENT_LINE: Paint = paint(0xe48c9e, 0x8c4655);
pub const ACCENT_TINT: Paint = paint(0xfdf1f3, 0x2b1b1f);
pub const TAB_LINE: Paint = paint(0xe18496, 0xe56f87);
pub const WARNING: Paint = paint(0xbf8803, 0xd6a13a);
pub const READY: Paint = paint(0x39b980, 0x45c08a);

/// Whether the dark look is on. Follows the theme, which `prefs` picks.
static DARK: AtomicBool = AtomicBool::new(false);

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn color(paint: Paint) -> Hsla {
    rgb(if is_dark() { paint.dark } else { paint.light }).into()
}

/// Laid over the window behind the palette.
pub fn shade() -> Hsla {
    gpui::black().opacity(if is_dark() { 0.7 } else { 0.35 })
}

pub fn icon(name: &str, size: f32, paint: Paint) -> Svg {
    svg()
        .path(SharedString::from(format!("ide/icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color(paint))
}

/// One line of text at an exact size.
pub fn label(text: impl Into<SharedString>, size: f32, paint: Paint) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.4).round()))
        .text_color(color(paint))
        .whitespace_nowrap()
        .child(text.into())
}

pub fn semibold(text: impl Into<SharedString>, size: f32, paint: Paint) -> Div {
    label(text, size, paint).font_weight(FontWeight::SEMIBOLD)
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
        .child(icon(icon_name, 14., NORMAL))
        .child(label(text, 11., NORMAL))
}

/// An on/off switch, drawn around a knob of this size.
pub fn switch(on: bool, knob: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w(px(knob * 2. + 4.))
        .h(px(knob + 4.))
        .p(px(2.))
        .rounded_full()
        .bg(color(if on { ACCENT } else { HANDLE }))
        .when(on, |track| track.justify_end())
        .child(div().size(px(knob)).rounded_full().bg(color(KNOB)))
}

/// A square button with only an icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon_name: &str,
    side: f32,
    size: f32,
    paint: Paint,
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
        .child(icon(icon_name, size, paint))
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
