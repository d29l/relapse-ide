// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel under the editor: Problems and Output. Redraws apart from the code.

use editor::{Editor, EditorEvent};
use gpui::{
    AnyElement, ClipboardItem, Context, Entity, EventEmitter, Focusable as _, FollowMode,
    ListAlignment, ListState, MouseButton, MouseDownEvent, SharedString, Window, div, list,
    prelude::*, px,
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
    level: Level,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Print,
    Warning,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Problems,
    Output,
}

pub struct Output {
    lines: Vec<Line>,
    /// The lines that are listed: all of them, unless something is picked or typed.
    shown: Vec<usize>,
    /// Lists only these.
    only: Option<Level>,
    typed: String,
    filter: Entity<Editor>,
    /// How many warnings and errors there are.
    counts: [usize; 2],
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
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = text_field("Filter...", 11., window, cx);
        cx.subscribe(&filter, |this, filter, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.typed = filter.read(cx).text(cx).trim().to_lowercase();
                this.sift(cx);
            }
        })
        .detach();
        let list = ListState::new(0, ListAlignment::Top, px(200.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            lines: Vec::new(),
            shown: Vec::new(),
            only: None,
            typed: String::new(),
            filter,
            counts: [0; 2],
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

    fn fits(&self, line: &Line) -> bool {
        self.only.is_none_or(|only| only == line.level)
            && (self.typed.is_empty() || line.text.to_lowercase().contains(&self.typed))
    }

    /// Finds the lines to list, after a filter changed.
    fn sift(&mut self, cx: &mut Context<Self>) {
        self.shown = (0..self.lines.len())
            .filter(|index| self.fits(&self.lines[*index]))
            .collect();
        self.list.reset(self.shown.len());
        self.list.set_follow_mode(FollowMode::Tail);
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
            let lines = this.shown.iter().map(|index| &this.lines[*index]);
            let lines: Vec<&str> = lines.map(|line| line.text.as_ref()).collect();
            cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\n")));
        });
        let copy_all = if self.shown.len() < self.lines.len() {
            "Copy what is listed"
        } else {
            "Copy everything"
        };
        self.open_menu(event.position, window, cx, move |menu| {
            menu.entry("Copy line", None, move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(line.clone()))
            })
            .entry(copy_all, None, all)
        });
    }

    fn output_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let index = self.shown[index];
        let line = &self.lines[index];
        let paint = match line.level {
            Level::Error => ACCENT,
            Level::Warning => WARNING,
            Level::Print => NORMAL,
        };
        div()
            .w_full()
            .text_size(px(11.))
            .line_height(px(17.))
            .text_color(color(paint))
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
            .child(icon(icon_name, 14., hex))
            .child(label(problem.text.clone(), 11., NORMAL).truncate())
            .child(label(
                format!(
                    "{}:{}:{}",
                    problem.file,
                    problem.at.row + 1,
                    problem.at.column + 1
                ),
                10.5,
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
        let level = match level {
            "error" => Level::Error,
            "warn" | "warning" => Level::Warning,
            _ => Level::Print,
        };
        let time = chrono::Local::now().format("%H:%M");
        if self.lines.len() == MOST_LINES {
            let dropped = MOST_LINES / 10;
            for line in self.lines.drain(..dropped) {
                count(&mut self.counts, line.level, |count| *count -= 1);
            }
            let gone = self.shown.partition_point(|index| *index < dropped);
            self.shown.drain(..gone);
            self.shown.iter_mut().for_each(|index| *index -= dropped);
            self.list.splice(0..gone, 0);
        }
        count(&mut self.counts, level, |count| *count += 1);
        let line = Line {
            text: format!("[{time}] {text}").into(),
            level,
        };
        if self.fits(&line) {
            let end = self.shown.len();
            self.shown.push(self.lines.len());
            self.list.splice(end..end, 1);
        }
        self.lines.push(line);
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        self.counts = [0; 2];
        self.sift(cx);
    }

    /// All, warnings or errors.
    fn levels(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let choices = [
            ("all", "All", None, 0, QUIET),
            (
                "warnings",
                "Warnings",
                Some(Level::Warning),
                self.counts[0],
                WARNING,
            ),
            (
                "errors",
                "Errors",
                Some(Level::Error),
                self.counts[1],
                ACCENT,
            ),
        ]
        .map(|(id, name, level, count, paint)| {
            let picked = self.only == level;
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .h(px(24.))
                .px(px(8.))
                .gap(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .when(picked, |choice| choice.bg(color(HOVER)))
                .when(!picked, |choice| {
                    choice.hover(|style| style.bg(color(ROW_HOVER)))
                })
                .child(label(name, 11., if picked { STRONG } else { NORMAL }))
                .when(count > 0, |choice| {
                    choice.child(label(count.to_string(), 10.5, paint))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.only = level;
                    this.sift(cx);
                }))
        });
        div().flex().flex_none().gap(px(2.)).children(choices)
    }

    fn filter_box(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let clear = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.filter
                .update(cx, |filter, cx| filter.clear(window, cx));
        };
        div()
            .id("filter")
            .key_context("OutputFilter")
            .on_action(
                cx.listener(move |this, _: &::menu::Cancel, window, cx| clear(this, window, cx)),
            )
            .flex()
            .flex_shrink(1.)
            .items_center()
            .w(px(170.))
            .min_w(px(70.))
            .h(px(24.))
            .pl(px(7.))
            .pr(px(3.))
            .gap(px(6.))
            .rounded(px(5.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(EDITOR))
            .cursor_text()
            .child(icon("magnify", 13., QUIET))
            .child(div().flex_1().min_w_0().child(self.filter.clone()))
            .when(!self.typed.is_empty(), |filter| {
                filter.child(
                    icon_button("end-filter", "close", 18., 11., QUIET)
                        .on_click(cx.listener(move |this, _, window, cx| clear(this, window, cx))),
                )
            })
            .on_click(cx.listener(|this, _, window, cx| {
                let focus = this.filter.focus_handle(cx);
                window.focus(&focus, cx);
            }))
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
            .flex_none()
            .items_center()
            .h_full()
            .px(px(12.))
            .border_color(color(BAR_LINE))
            .cursor_pointer()
            .when(active, |tab| tab.border_x_1().bg(color(RAISED)))
            .when(!active, |tab| tab.hover(|style| style.bg(color(ROW_HOVER))))
            .child(icon(icon_name, 14., if active { STRONG } else { QUIET }))
            .child(space(px(7.)))
            .child(label(name, 11., strong))
            .child(space(px(6.)))
            .child(label(count, 10.5, QUIET))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show(page, cx);
                cx.emit(Shown);
            }))
    }
}

/// Changes how many warnings or errors there are.
fn count(counts: &mut [usize; 2], level: Level, change: impl FnOnce(&mut usize)) {
    match level {
        Level::Print => {}
        Level::Warning => change(&mut counts[0]),
        Level::Error => change(&mut counts[1]),
    }
}

impl Render for Output {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = match self.page {
            Page::Problems if self.problems.is_empty() => Some("No problems in the open tabs."),
            Page::Output if self.lines.is_empty() => Some("What your scripts print shows up here."),
            Page::Output if self.shown.is_empty() => Some("No line fits the filter."),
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
                11.,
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
                    .child(div().flex_1().min_w(px(8.)))
                    .when(self.page == Page::Output, |bar| {
                        bar.gap(px(0.))
                            .child(self.levels(cx))
                            .child(space(px(8.)))
                            .child(self.filter_box(cx))
                            .child(space(px(8.)))
                            .child(
                                div()
                                    .id("clear-output")
                                    .flex()
                                    .flex_none()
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
                                    .child(icon("notification-clear-all", 14., NORMAL))
                                    .child(semibold("Clear", 11., NORMAL))
                                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                            )
                    }),
            )
            .child(match empty {
                Some(text) => div()
                    .flex_1()
                    .px(px(12.))
                    .pt(px(8.))
                    .child(label(text, 11., QUIET)),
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
