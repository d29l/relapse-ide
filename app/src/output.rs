// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel under the editor: Problems and Output. Redraws apart from the code.

use gpui::{
    AnyElement, ClipboardItem, Context, Entity, EventEmitter, FollowMode, ListAlignment, ListState,
    MouseButton, MouseDownEvent, SharedString, Window, div, list, prelude::*, px,
};
use language::{Buffer, Point};

use crate::{
    look::*,
    menu::{HasMenu, Menu},
    problems::Problem,
};

const MOST_LINES: usize = 5000;

struct Line {
    text: SharedString,
    color: Paint,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Problems,
    Output,
}

pub struct Output {
    lines: Vec<Line>,
    list: ListState,
    problems: Vec<Problem>,
    problem_list: ListState,
    page: Page,
    menu: Option<Menu>,
}

/// A problem was clicked.
pub struct GoTo(pub Entity<Buffer>, pub Point);

impl EventEmitter<GoTo> for Output {}

/// One of the two pages was clicked.
pub struct Shown;

impl EventEmitter<Shown> for Output {}

impl HasMenu for Output {
    fn menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
}

impl Output {
    pub fn new(_: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(200.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            lines: Vec::new(),
            list,
            problems: Vec::new(),
            problem_list: ListState::new(0, ListAlignment::Top, px(200.)),
            page: Page::Output,
            menu: None,
        }
    }

    pub fn set_problems(&mut self, problems: Vec<Problem>, cx: &mut Context<Self>) {
        if self.problems.is_empty() && problems.is_empty() {
            return;
        }
        self.problem_list
            .splice(0..self.problems.len(), problems.len());
        self.problems = problems;
        cx.notify();
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    fn line_menu(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line) = self.lines.get(index) else {
            return;
        };
        let line = line.text.to_string();
        let all = window.handler_for(&cx.entity(), |this, _, cx| {
            let lines: Vec<&str> = this.lines.iter().map(|line| line.text.as_ref()).collect();
            cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\n")));
        });
        self.open_menu(event.position, window, cx, move |menu| {
            menu.entry("Copy line", None, move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(line.clone()))
            })
            .entry("Copy everything", None, all)
        });
    }

    fn output_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let line = &self.lines[index];
        div()
            .w_full()
            .text_size(px(11.5))
            .line_height(px(17.))
            .text_color(color(line.color))
            .child(line.text.clone())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event, window, cx| {
                    this.line_menu(index, event, window, cx)
                }),
            )
            .into_any_element()
    }

    fn problem_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let problem = &self.problems[index];
        let (icon_name, hex) = if problem.error {
            ("alert-circle-outline", ACCENT)
        } else {
            ("alert-outline", WARNING)
        };
        div()
            .id(index)
            .flex()
            .items_center()
            .w_full()
            .h(px(24.))
            .px(px(6.))
            .gap(px(7.))
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|style| style.bg(color(ROW_HOVER)))
            .child(icon(icon_name, 13., hex))
            .child(label(problem.text.clone(), 11.5, NORMAL).truncate())
            .child(label(
                format!(
                    "{}:{}:{}",
                    problem.file,
                    problem.at.row + 1,
                    problem.at.column + 1
                ),
                11.,
                QUIET,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(problem) = this.problems.get(index) {
                    cx.emit(GoTo(problem.buffer.clone(), problem.at));
                }
            }))
            .into_any_element()
    }

    pub fn push(&mut self, level: &str, text: &str, cx: &mut Context<Self>) {
        let color = match level {
            "error" => ACCENT,
            "warn" | "warning" => WARNING,
            _ => NORMAL,
        };
        let time = chrono::Local::now().format("%H:%M");
        if self.lines.len() == MOST_LINES {
            let dropped = MOST_LINES / 10;
            self.lines.drain(..dropped);
            self.list.splice(0..dropped, 0);
        }
        let end = self.lines.len();
        self.lines.push(Line {
            text: format!("[{time}] {text}").into(),
            color,
        });
        self.list.splice(end..end, 1);
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        self.list.reset(0);
        cx.notify();
    }

    fn tab(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.page == page;
        let (id, icon_name, name, count) = match page {
            Page::Problems => ("problems", "alert-circle-outline", "Problems", {
                let errors = self.problems.iter().filter(|problem| problem.error).count();
                SharedString::from(format!("{errors} / {}", self.problems.len() - errors))
            }),
            Page::Output => (
                "output",
                "console",
                "Output",
                self.lines.len().to_string().into(),
            ),
        };
        let strong = if active { STRONG } else { NORMAL };
        div()
            .id(id)
            .flex()
            .items_center()
            .h_full()
            .px(px(12.))
            .border_color(color(BAR_LINE))
            .cursor_pointer()
            .when(active, |tab| tab.border_x_1().bg(color(RAISED)))
            .when(!active, |tab| tab.hover(|style| style.bg(color(ROW_HOVER))))
            .child(icon(icon_name, 13., if active { STRONG } else { QUIET }))
            .child(space(px(7.)))
            .child(label(name, 12., strong))
            .child(space(px(6.)))
            .child(label(count, 11., QUIET))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show(page, cx);
                cx.emit(Shown);
            }))
    }
}

impl Render for Output {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = match self.page {
            Page::Problems if self.problems.is_empty() => {
                Some("No syntax errors in the open tabs.")
            }
            Page::Output if self.lines.is_empty() => Some("What your scripts print shows up here."),
            _ => None,
        };
        let (rows, edge) = match self.page {
            Page::Problems => (
                list(
                    self.problem_list.clone(),
                    cx.processor(|this, index: usize, _, cx| this.problem_row(index, cx)),
                ),
                6.,
            ),
            Page::Output => (
                list(
                    self.list.clone(),
                    cx.processor(|this, index: usize, _, cx| this.output_row(index, cx)),
                ),
                12.,
            ),
        };
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(color(PANEL))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(33.))
                    .pr(px(8.))
                    .child(self.tab(Page::Problems, cx))
                    .child(self.tab(Page::Output, cx))
                    .child(div().flex_1())
                    .when(self.page == Page::Output, |bar| {
                        bar.child(
                            div()
                                .id("clear-output")
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .w(px(67.))
                                .h(px(24.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(color(OUTLINE))
                                .bg(color(RAISED))
                                .cursor_pointer()
                                .hover(|style| style.bg(color(HOVER)))
                                .child(icon("notification-clear-all", 13., NORMAL))
                                .child(semibold("Clear", 11.5, NORMAL))
                                .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                        )
                    }),
            )
            .child(match empty {
                Some(text) => div()
                    .flex_1()
                    .px(px(12.))
                    .pt(px(8.))
                    .child(label(text, 11.5, QUIET)),
                None => div()
                    .flex_1()
                    .min_h_0()
                    .px(px(edge))
                    .pt(px(8.))
                    .pb(px(6.))
                    .child(rows.size_full()),
            })
            .children(self.menu.as_ref().map(Menu::element))
    }
}
