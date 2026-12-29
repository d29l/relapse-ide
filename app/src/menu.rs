// SPDX-License-Identifier: GPL-3.0-or-later
//! Right-click menus and question dialogs.

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Pixels,
    Point, PromptButton, PromptHandle, PromptLevel, PromptResponse, RenderablePromptHandle,
    SharedString, Subscription, Window, anchored, deferred, div, prelude::*, px,
};
use ui::{ContextMenu, ListItemSpacing};

use crate::look::*;

pub struct Menu {
    view: Entity<ContextMenu>,
    pub at: Point<Pixels>,
    _closed: Subscription,
}

pub trait HasMenu: Sized + 'static {
    fn menu(&mut self) -> &mut Option<Menu>;

    fn open_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(ContextMenu) -> ContextMenu + 'static,
    ) {
        let before = window.focused(cx);
        let view = ContextMenu::build(window, cx, |menu, _, _| {
            build(menu.spacing(ListItemSpacing::Sparse))
        });
        window.focus(&view.focus_handle(cx), cx);
        let closed = cx.subscribe_in(
            &view,
            window,
            move |this, view, _: &DismissEvent, window, cx| {
                // Unless the chosen entry moved the focus itself.
                if view.focus_handle(cx).contains_focused(window, cx)
                    && let Some(before) = &before
                {
                    window.focus(before, cx);
                }
                *this.menu() = None;
                cx.notify();
            },
        );
        *self.menu() = Some(Menu {
            view,
            at,
            _closed: closed,
        });
        cx.notify();
    }
}

impl Menu {
    pub fn element(&self) -> impl IntoElement + use<> {
        deferred(
            anchored()
                .position(self.at)
                .snap_to_window_with_margin(px(8.))
                .child(self.view.clone()),
        )
        .with_priority(1)
    }
}

/// The dialog `window.prompt` shows. The first button is the main one, the last one backs out.
struct Dialog {
    message: SharedString,
    detail: Option<SharedString>,
    buttons: Vec<SharedString>,
    picked: usize,
    focus: FocusHandle,
}

pub fn init(cx: &mut App) {
    cx.set_prompt_builder(
        |_: PromptLevel,
         message: &str,
         detail: Option<&str>,
         buttons: &[PromptButton],
         handle: PromptHandle,
         window: &mut Window,
         cx: &mut App|
         -> RenderablePromptHandle {
            let dialog = cx.new(|cx| Dialog {
                message: message.to_string().into(),
                detail: detail.map(|detail| detail.to_string().into()),
                buttons: buttons
                    .iter()
                    .map(|button| button.label().clone())
                    .collect(),
                picked: 0,
                focus: cx.focus_handle(),
            });
            handle.with_view(dialog, window, cx)
        },
    );
}

impl EventEmitter<PromptResponse> for Dialog {}

impl Focusable for Dialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Dialog {
    fn step(&mut self, by: usize, cx: &mut Context<Self>) {
        self.picked = (self.picked + by) % self.buttons.len();
        cx.notify();
    }
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.buttons.len() - 1;
        // Drawn right to left, so the main button sits in the corner.
        let buttons = self.buttons.iter().enumerate().rev().map(|(index, text)| {
            let main = index == 0;
            div()
                .id(index)
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(12.))
                .rounded(px(5.))
                .border_1()
                .border_color(color(if self.picked == index {
                    ACCENT_LINE
                } else {
                    OUTLINE
                }))
                .bg(color(RAISED))
                .cursor_pointer()
                .hover(|style| style.bg(color(if main { ACCENT_TINT } else { HOVER })))
                .child(semibold(
                    text.clone(),
                    11.,
                    if main { ACCENT } else { NORMAL },
                ))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(index))))
        });
        div()
            .size_full()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.18))
            .font_family(UI_FONT)
            .child(
                div()
                    .key_context("Dialog")
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &::menu::Confirm, _, cx| {
                        cx.emit(PromptResponse(this.picked))
                    }))
                    .on_action(cx.listener(move |_, _: &::menu::Cancel, _, cx| {
                        cx.emit(PromptResponse(last))
                    }))
                    // Drawn right to left, so "next" is the one to the left.
                    .on_action(cx.listener(|this, _: &::menu::SelectNext, _, cx| this.step(1, cx)))
                    .on_action(cx.listener(move |this, _: &::menu::SelectPrevious, _, cx| {
                        this.step(last, cx)
                    }))
                    .flex()
                    .flex_col()
                    .w(px(380.))
                    .p(px(16.))
                    .gap(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(color(OUTLINE))
                    .bg(color(POPUP))
                    .shadow_lg()
                    .child(semibold(self.message.clone(), 12.5, STRONG).whitespace_normal())
                    .children(
                        self.detail
                            .clone()
                            .map(|detail| label(detail, 11., NORMAL).whitespace_normal()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .pt(px(12.))
                            .gap(px(6.))
                            .children(buttons),
                    ),
            )
    }
}
