// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel under the editor: Problems and Output. Redraws apart from the code.

use gpui::{
    Context, FollowMode, ListAlignment, ListState, SharedString, Window, div, list, prelude::*, px,
};

use crate::look::*;

const MOST_LINES: usize = 5000;

struct Line {
    text: SharedString,
    color: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Problems,
    Output,
}

pub struct Output {
    lines: Vec<Line>,
    list: ListState,
    page: Page,
}

impl Output {
    pub fn new(_: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(200.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            lines: Vec::new(),
            list,
            page: Page::Output,
        }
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
            Page::Problems => (
                "problems",
                "alert-circle-outline",
                "Problems",
                SharedString::from("0 / 0"),
            ),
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
            .when(!active, |tab| tab.hover(|style| style.bg(color(EDITOR))))
            .child(icon(icon_name, 13., if active { STRONG } else { QUIET }))
            .child(space(px(7.)))
            .child(label(name, 12., strong))
            .child(space(px(6.)))
            .child(label(count, 11., QUIET))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.page = page;
                cx.notify();
            }))
    }
}

impl Render for Output {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = match self.page {
            Page::Problems => Some("No problems found. Checking scripts for mistakes comes later."),
            Page::Output if self.lines.is_empty() => Some("What your scripts print shows up here."),
            Page::Output => None,
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(WHITE))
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
                    .child(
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
                    ),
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
                    .px(px(12.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .child(
                        list(
                            self.list.clone(),
                            cx.processor(|this, index: usize, _, _| {
                                let line = &this.lines[index];
                                div()
                                    .w_full()
                                    .text_size(px(11.5))
                                    .line_height(px(17.))
                                    .text_color(color(line.color))
                                    .child(line.text.clone())
                                    .into_any_element()
                            }),
                        )
                        .size_full(),
                    ),
            })
    }
}
