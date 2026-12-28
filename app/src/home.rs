// SPDX-License-Identifier: GPL-3.0-or-later
//! The page shown when no script is open: ways to start, and the last scripts.

use std::path::PathBuf;

use gpui::{Context, IntoElement, Window, div, prelude::*, px};

use crate::{look::*, prefs::Prefs, shell::Shell, sidebar::file_name};

struct Start {
    icon: &'static str,
    title: &'static str,
    keys: &'static str,
    run: fn(&mut Shell, &mut Window, &mut Context<Shell>),
}

static STARTS: &[Start] = &[
    Start {
        icon: "file-plus-outline",
        title: "New script",
        keys: "Ctrl+T",
        run: |shell, window, cx| shell.new_tab(window, cx),
    },
    Start {
        icon: "file-document-outline",
        title: "Open file...",
        keys: "Ctrl+O",
        run: |shell, window, cx| shell.ask_open(window, cx),
    },
    Start {
        icon: "folder-outline",
        title: "Open folder...",
        keys: "Ctrl+K Ctrl+O",
        run: |shell, window, cx| shell.ask_folder(window, cx),
    },
    Start {
        icon: "account-multiple-outline",
        title: "Launch an account...",
        keys: "",
        run: |shell, window, cx| shell.open_accounts(window, cx),
    },
    Start {
        icon: "magnify",
        title: "All commands",
        keys: "Ctrl+Shift+P",
        run: |shell, window, cx| shell.toggle_palette(window, cx),
    },
];

pub fn home(recents: Vec<PathBuf>, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let starts: Vec<_> = STARTS
        .iter()
        .enumerate()
        .map(|(index, start)| {
            row(("start", index))
                .child(icon(start.icon, 14., ACCENT))
                .child(label(start.title, 12., NORMAL).flex_1())
                .child(label(start.keys, 10.5, QUIET))
                .on_click(cx.listener(|this, _, window, cx| (start.run)(this, window, cx)))
        })
        .collect();
    let none = recents.is_empty();
    let recents: Vec<_> = recents
        .into_iter()
        .enumerate()
        .map(|(index, path)| {
            let folder = path.parent().map(short_path).unwrap_or_default();
            row(("recent", index))
                .child(
                    label(file_name(&path), 12., ACCENT)
                        .flex_shrink(1.)
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    label(folder.to_string_lossy().into_owned(), 11., QUIET)
                        .flex_1()
                        .min_w(px(40.))
                        .truncate(),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open(path.clone(), window, cx)),
                )
        })
        .collect();
    let at_start = cx.global::<Prefs>().home;

    div()
        .id("home-page")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .bg(color(EDITOR))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .max_w(px(820.))
                .m_auto()
                .px(px(32.))
                .py(px(20.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(icon("relapse", 36., STRONG).h(px(30.)))
                        .child(label("RELAPSE", 25., STRONG).font_weight(gpui::FontWeight::BOLD)),
                )
                .child(
                    div()
                        .flex()
                        .pt(px(26.))
                        .gap(px(44.))
                        .child(column("Start").w(px(270.)).flex_none().children(starts))
                        .child(column("Recent").flex_1().min_w_0().children(recents).when(
                            none,
                            |column| {
                                column.child(label("No recent scripts yet.", 12., QUIET).py(px(5.)))
                            },
                        )),
                ),
        )
        .child(
            div()
                .id("home-at-start")
                .flex()
                .flex_none()
                .items_center()
                .self_center()
                .mb(px(14.))
                .px(px(8.))
                .h(px(26.))
                .gap(px(7.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|style| style.bg(color(HOVER)))
                .child(if at_start {
                    icon("checkbox-marked", 14., ACCENT)
                } else {
                    icon("checkbox-blank-outline", 14., QUIET)
                })
                .child(label("Show Home at start", 11., NORMAL))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_home_at_start(cx))),
        )
}

fn column(title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .child(semibold(title, 14., STRONG).pb(px(6.)))
}

fn row(id: (&'static str, usize)) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(28.))
        .mx(px(-8.))
        .px(px(8.))
        .gap(px(9.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(color(HOVER)))
}
