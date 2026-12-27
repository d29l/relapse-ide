// SPDX-License-Identifier: GPL-3.0-or-later
//! The functions of a script, and the list to jump to one.

use std::{ops::Range, rc::Rc};

use editor::{Editor, EditorEvent};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, MouseButton,
    ScrollStrategy, SharedString, UniformListScrollHandle, Window, anchored, deferred, div,
    prelude::*, px, uniform_list,
};
use language::{BufferSnapshot, Point};

use crate::look::*;

const ROW: f32 = 25.;
const MOST_ROWS: f32 = 14.;

#[derive(Debug, PartialEq)]
pub struct Function {
    pub name: SharedString,
    pub at: Point,
    /// The last row of it.
    pub end: u32,
    /// How many functions it is in.
    pub depth: usize,
}

/// Every function that has a name. Slow for a big file: call it in the background.
pub fn functions(snapshot: &BufferSnapshot) -> Vec<Function> {
    let Some(layer) = snapshot.syntax_layers().next() else {
        return Vec::new();
    };
    let text = |range: Range<usize>| snapshot.text_for_range(range).collect::<String>();
    let mut found = Vec::new();
    let mut around: Vec<usize> = Vec::new();
    let mut cursor = layer.node().walk();
    loop {
        let node = cursor.node();
        let name = match node.kind() {
            "function_declaration"
            | "local_function_declaration"
            | "const_function_declaration" => node.child_by_field_name("name"),
            // `name = function()`, also in a table or with more than one name.
            "function_definition" => node.parent().and_then(|parent| match parent.kind() {
                "field" => {
                    let name = parent.child_by_field_name("name")?;
                    match name.kind() {
                        "string" => name.named_child(0),
                        _ => Some(name),
                    }
                }
                "expression_list" => {
                    let mut values = parent.walk();
                    let index = parent
                        .named_children(&mut values)
                        .position(|value| value == node)?;
                    parent.prev_named_sibling()?.named_child(index as u32)
                }
                _ => None,
            }),
            _ => None,
        };
        if let Some(name) = name {
            let start = name.start_byte();
            around.retain(|end| *end > start);
            // Names never have more than one line.
            let name = text(name.byte_range());
            found.push(Function {
                name: name.lines().next().unwrap_or_default().to_owned().into(),
                at: snapshot.offset_to_point(start),
                end: snapshot.offset_to_point(node.end_byte()).row,
                depth: around.len(),
            });
            around.push(node.end_byte());
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

/// The innermost one around a row.
pub fn around(functions: &[Function], row: u32) -> Option<usize> {
    functions
        .iter()
        .rposition(|function| (function.at.row..=function.end).contains(&row))
}

pub enum OutlineEvent {
    Chosen(Point),
    Closed,
}

pub struct Outline {
    functions: Rc<[Function]>,
    field: Entity<Editor>,
    /// Those that match, in the script's order.
    rows: Vec<usize>,
    /// The one the cursor is in.
    here: Option<usize>,
    picked: usize,
    list: UniformListScrollHandle,
}

impl EventEmitter<OutlineEvent> for Outline {}

impl Focusable for Outline {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Outline {
    pub fn new(
        functions: Rc<[Function]>,
        row: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = text_field("Go to function...", 11.5, window, cx);
        cx.subscribe(&field, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::BufferEdited => this.find(cx),
            EditorEvent::Blurred => cx.emit(OutlineEvent::Closed),
            _ => {}
        })
        .detach();
        let here = around(&functions, row);
        let list = UniformListScrollHandle::new();
        list.scroll_to_item(here.unwrap_or(0), ScrollStrategy::Center);
        Self {
            rows: (0..functions.len()).collect(),
            functions,
            field,
            here,
            picked: here.unwrap_or(0),
            list,
        }
    }

    fn typed(&self, cx: &App) -> String {
        self.field.read(cx).text(cx).trim().to_lowercase()
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.rows = (0..self.functions.len())
            .filter(|index| {
                let name = self.functions[*index].name.to_lowercase();
                typed.split_whitespace().all(|word| name.contains(word))
            })
            .collect();
        // The first whose name starts like that, before one that only has it somewhere.
        self.picked = if typed.is_empty() {
            self.here.unwrap_or(0)
        } else {
            self.rows
                .iter()
                .position(|index| {
                    self.functions[*index]
                        .name
                        .to_lowercase()
                        .starts_with(&typed)
                })
                .unwrap_or(0)
        };
        self.list
            .scroll_to_item(self.picked, ScrollStrategy::Center);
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

    fn choose(&self, index: usize, cx: &mut Context<Self>) {
        if let Some(function) = self.rows.get(index) {
            cx.emit(OutlineEvent::Chosen(self.functions[*function].at));
        }
    }

    fn row(&self, index: usize, flat: bool, cx: &mut Context<Self>) -> AnyElement {
        let function = &self.functions[self.rows[index]];
        let here = self.here == Some(self.rows[index]);
        // Deep ones must keep room for their name.
        let depth = if flat { 0 } else { function.depth.min(8) };
        div()
            .id(index)
            .flex()
            .items_center()
            .w_full()
            .h(px(ROW))
            .pl(px(10. + depth as f32 * 13.))
            .pr(px(12.))
            .gap(px(7.))
            .cursor_pointer()
            .when(index == self.picked, |row| row.bg(color(HOVER)))
            .child(icon(
                "function-variant",
                12.,
                if here { ACCENT } else { QUIET },
            ))
            .child(
                label(function.name.clone(), 11.5, STRONG)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(label((function.at.row + 1).to_string(), 10., QUIET).flex_none())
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

impl Render for Outline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.rows.len().saturating_sub(1);
        let flat = !self.typed(cx).is_empty();
        let empty = if self.functions.is_empty() {
            "No functions in this script."
        } else {
            "No function has that name."
        };
        let list = div()
            .id("outline")
            .key_context("Outline")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                // The cursor stays in the field.
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_action(cx.listener(|this, _: &::menu::Confirm, _, cx| this.choose(this.picked, cx)))
            .on_action(cx.listener(|_, _: &::menu::Cancel, _, cx| cx.emit(OutlineEvent::Closed)))
            .on_action(cx.listener(|this, _: &::menu::SelectNext, _, cx| this.step(1, cx)))
            .on_action(
                cx.listener(move |this, _: &::menu::SelectPrevious, _, cx| this.step(last, cx)),
            )
            .flex()
            .flex_col()
            .w(px(330.))
            .rounded(px(7.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(POPUP))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(34.))
                    .px(px(10.))
                    .gap(px(7.))
                    .border_b_1()
                    .border_color(color(OUTLINE))
                    .child(icon("magnify", 13., QUIET))
                    .child(div().flex_1().min_w_0().child(self.field.clone())),
            )
            .child(if self.rows.is_empty() {
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .child(label(empty, 11., QUIET))
                    .into_any_element()
            } else {
                let rows = (self.rows.len() as f32).min(MOST_ROWS);
                div()
                    .py(px(5.))
                    .child(
                        uniform_list(
                            "functions",
                            self.rows.len(),
                            cx.processor(move |this, range: Range<usize>, _, cx| {
                                range.map(|index| this.row(index, flat, cx)).collect()
                            }),
                        )
                        .track_scroll(&self.list)
                        .h(px(rows * ROW)),
                    )
                    .into_any_element()
            });
        let inside = anchored().snap_to_window_with_margin(px(8.)).child(list);
        deferred(div().absolute().top(px(24.)).left_0().child(inside)).with_priority(1)
    }
}
