// SPDX-License-Identifier: GPL-3.0-or-later
//! The list in the middle of the window: commands, or files after a ">".

use std::path::PathBuf;

use editor::{Editor, EditorEvent};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    MouseButton, ScrollStrategy, SharedString, UniformListScrollHandle, Window, deferred, div,
    prelude::*, px, uniform_list,
};

use crate::{look::*, shell::Shell, sidebar::Sidebar};

pub struct Command {
    pub icon: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    pub run: fn(&mut Shell, &mut Window, &mut Context<Shell>),
}

#[derive(Clone)]
pub enum Choice {
    Command(&'static Command),
    File(PathBuf),
}

pub enum PaletteEvent {
    Chosen(Choice),
    Closed,
}

struct Row {
    icon: &'static str,
    title: SharedString,
    detail: SharedString,
    choice: Choice,
}

pub struct Palette {
    commands: &'static [Command],
    sidebar: Entity<Sidebar>,
    field: Entity<Editor>,
    rows: Vec<Row>,
    picked: usize,
    list: UniformListScrollHandle,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Palette {
    pub fn new(
        commands: &'static [Command],
        sidebar: Entity<Sidebar>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = text_field("Type a command or > quick file...", 12.5, window, cx);
        cx.subscribe(&field, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::BufferEdited => {
                this.picked = 0;
                this.list.scroll_to_item(0, ScrollStrategy::Top);
                this.find(cx);
            }
            EditorEvent::Blurred => cx.emit(PaletteEvent::Closed),
            _ => {}
        })
        .detach();
        let mut this = Self {
            commands,
            sidebar,
            field,
            rows: Vec::new(),
            picked: 0,
            list: UniformListScrollHandle::new(),
        };
        this.find(cx);
        this
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let typed = self.field.read(cx).text(cx);
        self.rows = if let Some(name) = typed.trim_start().strip_prefix('>') {
            let files = self.sidebar.read(cx).quick_files(name, cx);
            files
                .into_iter()
                .map(|(path, title)| Row {
                    icon: "code-tags",
                    title,
                    detail: short_path(&path).to_string_lossy().into_owned().into(),
                    choice: Choice::File(path),
                })
                .collect()
        } else {
            let typed = typed.trim().to_lowercase();
            let words: Vec<&str> = typed.split_whitespace().collect();
            let mut found: Vec<_> = self
                .commands
                .iter()
                .filter_map(|command| {
                    let title = command.title.to_lowercase();
                    let detail = command.detail.to_lowercase();
                    let rank = if title.starts_with(&typed) {
                        0
                    } else if words.iter().all(|word| title.contains(word)) {
                        1
                    } else if words
                        .iter()
                        .all(|word| title.contains(word) || detail.contains(word))
                    {
                        2
                    } else {
                        return None;
                    };
                    Some((rank, command))
                })
                .collect();
            found.sort_by_key(|(rank, _)| *rank);
            found
                .into_iter()
                .map(|(_, command)| Row {
                    icon: command.icon,
                    title: command.title.into(),
                    detail: command.detail.into(),
                    choice: Choice::Command(command),
                })
                .collect()
        };
        cx.notify();
    }

    fn step(&mut self, by: usize, cx: &mut Context<Self>) {
        if !self.rows.is_empty() {
            self.picked = (self.picked + by) % self.rows.len();
            self.list
                .scroll_to_item(self.picked, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(index) {
            cx.emit(PaletteEvent::Chosen(row.choice.clone()));
        }
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        div()
            .id(index)
            .flex()
            .items_center()
            .w_full()
            .h(px(53.))
            .pl(px(17.))
            .pr(px(17.))
            .gap(px(11.))
            .cursor_pointer()
            .when(index == self.picked, |row| row.bg(color(HOVER)))
            .child(icon(row.icon, 14., QUIET))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(label(row.title.clone(), 12.5, STRONG).truncate())
                    .child(label(row.detail.clone(), 10.5, QUIET).truncate()),
            )
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.picked != index {
                    this.picked = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)))
            .into_any_element()
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.rows.len().saturating_sub(1);
        let panel = div()
            .id("palette")
            .key_context("Palette")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                // The cursor stays in the field.
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_action(cx.listener(|this, _: &::menu::Confirm, _, cx| this.choose(this.picked, cx)))
            .on_action(cx.listener(|_, _: &::menu::Cancel, _, cx| cx.emit(PaletteEvent::Closed)))
            .on_action(cx.listener(|this, _: &::menu::SelectNext, _, cx| this.step(1, cx)))
            .on_action(
                cx.listener(move |this, _: &::menu::SelectPrevious, _, cx| this.step(last, cx)),
            )
            .flex()
            .flex_col()
            .w(px(620.))
            .h(px(540.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(POPUP))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .p(px(9.))
                    .border_b_1()
                    .border_color(color(OUTLINE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(42.))
                            .px(px(13.))
                            .gap(px(13.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(color(OUTLINE))
                            .bg(color(EDITOR))
                            .child(icon("magnify", 14., QUIET))
                            .child(div().flex_1().min_w_0().child(self.field.clone())),
                    ),
            )
            .child(if self.rows.is_empty() {
                div()
                    .px(px(17.))
                    .py(px(20.))
                    .child(label("Nothing found.", 11., QUIET))
                    .into_any_element()
            } else {
                uniform_list(
                    "palette-rows",
                    self.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|index| this.row(index, cx)).collect()
                    }),
                )
                .track_scroll(&self.list)
                .flex_1()
                .py(px(6.))
                .into_any_element()
            });
        deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(shade())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)),
                )
                .child(panel),
        )
        .with_priority(1)
    }
}
