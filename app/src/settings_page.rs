// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings page: one column, every change counts at once.

use gpui::{
    AnyElement, App, Context, EventEmitter, PathPromptOptions, Window, div, prelude::*, px,
};

use crate::{
    look::*,
    prefs::{self, FONT_SIZES, Look, Prefs},
};

pub enum SettingsEvent {
    ScriptsFolder,
    Problems,
    Failed(String),
}

pub struct SettingsPage;

impl EventEmitter<SettingsEvent> for SettingsPage {}

impl SettingsPage {
    pub fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Prefs)) {
        if let Err(error) = prefs::change(cx, edit) {
            cx.emit(SettingsEvent::Failed(format!(
                "Can't save the settings: {error:#}"
            )));
        }
        cx.notify();
    }

    fn switch(
        &self,
        id: &'static str,
        name: &'static str,
        hint: &'static str,
        value: fn(&mut Prefs) -> &mut bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = *value(&mut cx.global::<Prefs>().clone());
        row(name, hint)
            .id(id)
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(px(32.))
                    .h(px(18.))
                    .p(px(2.))
                    .rounded_full()
                    .bg(color(if on { ACCENT } else { HANDLE }))
                    .when(on, |knob| knob.justify_end())
                    .child(div().size(px(14.)).rounded_full().bg(color(KNOB))),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change(cx, |prefs| {
                    let value = value(prefs);
                    *value = !*value;
                });
                if id == "problems" {
                    cx.emit(SettingsEvent::Problems);
                }
            }))
            .into_any_element()
    }

    fn look(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = cx.global::<Prefs>().look;
        let choices = [
            ("look-system", "System", Look::System),
            ("look-light", "Light", Look::Light),
            ("look-dark", "Dark", Look::Dark),
        ]
        .map(|(id, name, look)| {
            let picked = look == current;
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(24.))
                .px(px(12.))
                .rounded(px(4.))
                .border_1()
                .border_color(color(if picked { OUTLINE } else { BAR }))
                .bg(color(if picked { RAISED } else { BAR }))
                .cursor_pointer()
                .when(!picked, |choice| {
                    choice.hover(|style| style.bg(color(HOVER)))
                })
                .child(semibold(name, 11., if picked { STRONG } else { NORMAL }))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.change(cx, |prefs| prefs.look = look)),
                )
        });
        row("Theme", "System follows your desktop.")
            .child(
                div()
                    .flex()
                    .flex_none()
                    .p(px(2.))
                    .gap(px(2.))
                    .rounded(px(6.))
                    .bg(color(BAR))
                    .children(choices),
            )
            .into_any_element()
    }

    fn font_size(&self, cx: &mut Context<Self>) -> AnyElement {
        let size = cx.global::<Prefs>().font_size;
        let step = |id: &'static str, text: &'static str, by: i32| {
            let possible = FONT_SIZES.contains(&size.saturating_add_signed(by));
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .w(px(28.))
                .h_full()
                .child(label(text, 14., if possible { NORMAL } else { HANDLE }))
                .when(possible, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(color(HOVER)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change(cx, |prefs| {
                                prefs.font_size = prefs.font_size.saturating_add_signed(by)
                            })
                        }))
                })
        };
        row("Text size", "Of the code. Ctrl and + or - change it too.")
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(28.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(color(OUTLINE))
                    .bg(color(RAISED))
                    .overflow_hidden()
                    .child(step("smaller", "\u{2212}", -1))
                    .child(div().flex().justify_center().w(px(28.)).child(semibold(
                        size.to_string(),
                        11.,
                        STRONG,
                    )))
                    .child(step("bigger", "+", 1)),
            )
            .into_any_element()
    }

    pub fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            this.update(cx, |this, cx| match picked {
                Ok(Ok(Some(folders))) => {
                    let folder = folders.into_iter().next();
                    this.change(cx, |prefs| prefs.scripts = folder);
                    cx.emit(SettingsEvent::ScriptsFolder);
                }
                Ok(Err(error)) => cx.emit(SettingsEvent::Failed(format!(
                    "Can't ask for a folder: {error:#}"
                ))),
                _ => {}
            })
        })
        .detach();
    }

    fn scripts_folder(&self, cx: &mut Context<Self>) -> AnyElement {
        let folder = prefs::scripts_folder(cx);
        let changed = cx.global::<Prefs>().scripts.is_some();
        let button = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .h(px(28.))
                .px(px(12.))
                .rounded(px(5.))
                .border_1()
                .border_color(color(OUTLINE))
                .bg(color(RAISED))
                .cursor_pointer()
                .hover(|style| style.bg(color(HOVER)))
                .child(semibold(text, 11., NORMAL))
        };
        row(
            "Scripts folder",
            short_path(&folder).to_string_lossy().into_owned(),
        )
        .when(changed, |row| {
            row.child(
                button("reset", "Use Relapse's").on_click(cx.listener(|this, _, _, cx| {
                    this.change(cx, |prefs| prefs.scripts = None);
                    cx.emit(SettingsEvent::ScriptsFolder);
                })),
            )
        })
        .child(
            button("change", "Change...")
                .on_click(cx.listener(|this, _, _, cx| this.pick_folder(cx))),
        )
        .into_any_element()
    }
}

fn row(name: &'static str, hint: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .min_h(px(54.))
        .gap(px(8.))
        .border_b_1()
        .border_color(color(LINE))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(semibold(name, 12., STRONG))
                .child(label(hint, 11., QUIET).truncate()),
        )
}

fn title(text: &'static str) -> impl IntoElement {
    div()
        .pt(px(26.))
        .pb(px(4.))
        .child(semibold(text, 10., QUIET))
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .bg(color(PANEL))
            .child(
                div()
                    .w_full()
                    .max_w(px(640.))
                    .mx_auto()
                    .px(px(24.))
                    .pt(px(28.))
                    .pb(px(40.))
                    .child(semibold("Settings", 18., STRONG))
                    .child(title("LOOK"))
                    .child(self.look(cx))
                    .child(title("EDITOR"))
                    .child(self.font_size(cx))
                    .child(self.switch(
                        "wrap",
                        "Wrap long lines",
                        "Instead of scrolling sideways.",
                        |prefs| &mut prefs.word_wrap,
                        cx,
                    ))
                    .child(self.switch(
                        "minimap",
                        "Minimap",
                        "The small picture of the script at the right.",
                        |prefs| &mut prefs.minimap,
                        cx,
                    ))
                    .child(self.switch(
                        "pinned",
                        "Pinned lines",
                        "Keeps the function you're in at the top.",
                        |prefs| &mut prefs.pinned_lines,
                        cx,
                    ))
                    .child(self.switch(
                        "blink",
                        "Blinking cursor",
                        "",
                        |prefs| &mut prefs.cursor_blink,
                        cx,
                    ))
                    .child(self.switch(
                        "problems",
                        "Show errors and warnings",
                        "Underlined in the code and listed under Problems.",
                        |prefs| &mut prefs.problems,
                        cx,
                    ))
                    .child(self.switch(
                        "suggestions",
                        "Suggestions",
                        "While you type, with help for Roblox and Relapse functions. Uses luau-lsp, a 5 MB download.",
                        |prefs| &mut prefs.suggestions,
                        cx,
                    ))
                    .child(self.switch(
                        "from-game",
                        "Suggest what is in the game",
                        "Real object names while you type. Runs a small script in the game that only reads.",
                        |prefs| &mut prefs.from_game,
                        cx,
                    ))
                    .child(title("FILES"))
                    .child(self.switch(
                        "home",
                        "Show Home at start",
                        "When no scripts are open, instead of an empty one.",
                        |prefs| &mut prefs.home,
                        cx,
                    ))
                    .child(self.scripts_folder(cx)),
            )
    }
}

pub fn zoom(by: i32, cx: &mut App) {
    let result = prefs::change(cx, |prefs| {
        prefs.font_size = if by == 0 {
            Prefs::default().font_size
        } else {
            prefs.font_size.saturating_add_signed(by)
        }
    });
    if let Err(error) = result {
        log::error!("settings: {error:#}");
    }
}

/// Picks the look that isn't on.
pub fn swap_look(cx: &mut App) {
    let look = if is_dark() { Look::Light } else { Look::Dark };
    if let Err(error) = prefs::change(cx, |prefs| prefs.look = look) {
        log::error!("settings: {error:#}");
    }
}
