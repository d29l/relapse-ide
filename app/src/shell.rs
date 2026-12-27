// SPDX-License-Identifier: GPL-3.0-or-later
//! The window: title bar, navigation and tabs, editors, action bar and footer.

use std::path::{Path, PathBuf};

use editor::{Editor, EditorEvent};
use gpui::{
    AnyElement, App, ClipboardItem, Context, CursorStyle, Decorations, Entity, FocusHandle,
    Focusable, MouseButton, MouseDownEvent, PromptLevel, SharedString, StyleRefinement,
    TaskExt as _, Window, actions, deferred, div, prelude::*, px,
};
use language::{Buffer, LineEnding, Point};
use project::Project;

use crate::{
    look::*,
    output::Output,
    relapse::{self, Client, Link},
    sidebar::{OpenFile, Sidebar},
};

actions!(relapse_ide, [Save, Execute, NewTab, CloseTab, ToggleSplit]);

struct Tab {
    buffer: Entity<Buffer>,
    path: Option<PathBuf>,
    /// The second one is made the first time the tab is shown split.
    editors: Vec<Entity<Editor>>,
}

impl Tab {
    fn name(&self) -> SharedString {
        match self.path.as_deref().and_then(Path::file_name) {
            Some(name) => name.to_string_lossy().into_owned().into(),
            None => "Untitled".into(),
        }
    }
}

pub struct Shell {
    project: Entity<Project>,
    tabs: Vec<Tab>,
    active: usize,
    split: bool,
    sidebar: Entity<Sidebar>,
    output: Entity<Output>,
    link: Link,
    clients: Vec<Client>,
    /// The picked client's id. Kept while it is away, so a reload doesn't move the target.
    target: Option<String>,
    picker_open: bool,
    focus: FocusHandle,
}

fn scripts_folder() -> PathBuf {
    std::env::var_os("RELAPSE_IDE_SCRIPTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| paths::home_dir().join(".config/relapse/scripts"))
}

impl Shell {
    pub fn new(
        project: Entity<Project>,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sidebar = cx.new(|cx| Sidebar::new(&project, scripts_folder(), cx));
        cx.subscribe_in(&sidebar, window, |this, _, OpenFile(path), window, cx| {
            this.open(path.clone(), window, cx)
        })
        .detach();
        let (link, events) = Link::start();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |this, cx| this.on_relapse(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut this = Self {
            project,
            tabs: Vec::new(),
            active: 0,
            split: std::env::var_os("RELAPSE_IDE_SPLIT").is_some(),
            sidebar,
            output: cx.new(Output::new),
            link,
            clients: Vec::new(),
            target: None,
            picker_open: false,
            focus: cx.focus_handle(),
        };
        if files.is_empty() {
            this.new_tab(window, cx);
        }
        for file in files {
            this.open(file, window, cx);
        }
        this
    }

    // Tabs

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.path.as_ref() == Some(&path))
        {
            self.show(index, window, cx);
            return;
        }
        let buffer = self
            .project
            .update(cx, |project, cx| project.open_local_buffer(&path, cx));
        cx.spawn_in(window, async move |this, cx| {
            let buffer = buffer.await;
            this.update_in(cx, |this, window, cx| match buffer {
                Ok(buffer) => {
                    this.sidebar
                        .update(cx, |sidebar, cx| sidebar.opened(&path, cx));
                    this.add_tab(buffer, Some(path), window, cx);
                }
                Err(error) => this.say(
                    "error",
                    &format!("Can't open {}: {error:#}", path.display()),
                    cx,
                ),
            })
        })
        .detach_and_log_err(cx);
    }

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let languages = self.project.read(cx).languages().clone();
        let buffer = cx.new(|cx| Buffer::local("", cx));
        let luau = languages.language_for_name("Luau");
        cx.spawn({
            let buffer = buffer.clone();
            async move |_, cx| {
                let luau = luau.await?;
                buffer.update(cx, |buffer, cx| {
                    buffer.set_language_registry(languages);
                    buffer.set_language(Some(luau), cx);
                });
                anyhow::Ok(())
            }
        })
        .detach_and_log_err(cx);
        self.add_tab(buffer, None, window, cx);
    }

    fn add_tab(
        &mut self,
        buffer: Entity<Buffer>,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tabs.push(Tab {
            buffer,
            path,
            editors: Vec::new(),
        });
        self.show(self.tabs.len() - 1, window, cx);
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        self.make_editors(window, cx);
        if let Some(editor) = self.editor() {
            let focus = editor.focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn make_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = if self.split { 2 } else { 1 };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        while tab.editors.len() < wanted {
            let editor = cx.new(|cx| {
                Editor::for_buffer(tab.buffer.clone(), Some(self.project.clone()), window, cx)
            });
            // Dirty marks and the line and column live outside the editor.
            cx.subscribe(&editor, |_, _, event: &EditorEvent, cx| {
                if matches!(
                    event,
                    EditorEvent::DirtyChanged
                        | EditorEvent::Saved
                        | EditorEvent::SelectionsChanged { .. }
                ) {
                    cx.notify();
                }
            })
            .detach();
            editor.update(cx, |editor, cx| {
                editor.set_top_padding(8. / 18., window, cx)
            });
            tab.editors.push(editor);
        }
    }

    fn editor(&self) -> Option<&Entity<Editor>> {
        self.tabs.get(self.active)?.editors.first()
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let buffer = tab.buffer.clone();
        if !buffer.read(cx).is_dirty() {
            self.remove_tab(&buffer, window, cx);
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("{} has changes that aren't saved.", tab.name()),
            None,
            &["Keep open", "Discard changes"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(1) {
                this.update_in(cx, |this, window, cx| this.remove_tab(&buffer, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn remove_tab(&mut self, buffer: &Entity<Buffer>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.buffer == buffer) else {
            return;
        };
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.new_tab(window, cx);
            return;
        }
        let next = if index < self.active {
            self.active - 1
        } else {
            self.active.min(self.tabs.len() - 1)
        };
        self.show(next, window, cx);
    }

    fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.split = !self.split;
        self.show(self.active, window, cx);
    }

    // The action bar

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let name = tab.name();
        if tab.path.is_none() {
            self.say(
                "warn",
                "New tabs can't be saved to a file yet. That comes with the file list.",
                cx,
            );
            return;
        }
        let save = self.project.update(cx, |project, cx| {
            project.save_buffer(tab.buffer.clone(), cx)
        });
        cx.spawn(async move |this, cx| {
            if let Err(error) = save.await {
                this.update(cx, |this, cx| {
                    this.say("error", &format!("Can't save {name}: {error:#}"), cx)
                })
                .ok();
            }
        })
        .detach();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(self.active) {
            cx.write_to_clipboard(ClipboardItem::new_string(tab.buffer.read(cx).text()));
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.clear(window, cx));
        }
    }

    fn target(&self) -> Option<&Client> {
        match &self.target {
            Some(id) => self.clients.iter().find(|client| &client.id == id),
            None => self
                .clients
                .iter()
                .find(|client| client.ready)
                .or_else(|| self.clients.first()),
        }
    }

    fn execute(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.target().cloned() else {
            let text = if self.target.is_some() {
                "That client is gone. Pick another one."
            } else {
                "No Relapse client is running."
            };
            self.say("warn", text, cx);
            return;
        };
        if !client.ready {
            self.say(
                "warn",
                &format!(
                    "{} is running, but Relapse isn't in its game yet.",
                    client.profile
                ),
                cx,
            );
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let name = tab.name().to_string();
        let buffer = tab.buffer.read(cx);
        // What's on disk, unless there are unsaved edits: another program may have just changed it.
        let on_disk = tab.path.clone().filter(|_| !buffer.is_dirty());
        let text = buffer.text();
        cx.spawn(async move |this, cx| {
            let source = match on_disk {
                Some(path) => smol::fs::read_to_string(path).await.unwrap_or(text),
                None => text,
            };
            this.update(cx, |this, _| {
                this.link.execute(&[client.id], &name, &source)
            })
            .ok();
        })
        .detach();
    }

    // Relapse

    fn on_relapse(&mut self, event: relapse::Event, cx: &mut Context<Self>) {
        match event {
            relapse::Event::Clients { clients } => {
                if self.clients != clients {
                    self.clients = clients;
                    cx.notify();
                }
            }
            relapse::Event::Result {
                profile, ok: true, ..
            } => self.say("info", &format!("Sent to {profile}"), cx),
            relapse::Event::Result {
                profile, detail, ..
            } => {
                let detail = detail.unwrap_or_else(|| "Relapse refused the script.".into());
                self.say("error", &format!("[{profile}] {detail}"), cx);
            }
            relapse::Event::Output {
                profile,
                level,
                text,
            } => self.say(&level, &format!("[{profile}] {text}"), cx),
            relapse::Event::Stopped(reason) => {
                self.clients.clear();
                self.say("error", &reason, cx);
                cx.notify();
            }
        }
    }

    fn say(&self, level: &str, text: &str, cx: &mut Context<Self>) {
        self.output
            .update(cx, |output, cx| output.push(level, text, cx));
    }

    // Drawing

    fn title_bar(&self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let window_button = |id: &'static str, icon_name: &str| {
            icon_button(id, icon_name, 34., 13., NORMAL)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        div()
            .id("title-bar")
            .flex()
            .flex_none()
            .items_center()
            .h(px(42.))
            .pl(px(10.))
            .pr(px(5.))
            .border_b_1()
            .border_color(color(0xf0f2f5))
            .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| {
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .w(px(78.))
                    .h(px(26.))
                    .pl(px(9.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(color(OUTLINE))
                    .bg(color(RAISED))
                    .child(
                        label(
                            concat!(
                                env!("CARGO_PKG_VERSION_MAJOR"),
                                ".",
                                env!("CARGO_PKG_VERSION_MINOR")
                            ),
                            11.,
                            ACCENT,
                        )
                        .font_weight(gpui::FontWeight::BOLD),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(31.))
                            .h(px(13.))
                            .mr(px(8.))
                            .rounded(px(3.))
                            .bg(color(TICK))
                            .child(label("BETA", 9.5, QUIET).font_weight(gpui::FontWeight::BOLD)),
                    ),
            )
            .child(space(px(10.)))
            .child(label("Relapse IDE", 13., STRONG))
            .child(space(px(10.)))
            .child(tick(13.))
            .child(space(px(10.)))
            .child(label("Test window", 12., NORMAL))
            .child(div().flex_1())
            .child(window_button("discord", "discord"))
            .child(window_button("settings", "cog-outline"))
            .child(space(px(5.)))
            .child(div().w(px(1.)).h_full().bg(color(EDITOR)))
            .child(space(px(6.)))
            .child(
                window_button("minimize", "window-minimize")
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                window_button(
                    "maximize",
                    if window.is_maximized() {
                        "window-restore"
                    } else {
                        "window-maximize"
                    },
                )
                .on_click(|_, window, _| window.zoom_window()),
            )
            .child(window_button("close", "close").on_click(|_, window, _| window.remove_window()))
    }

    fn page(
        &self,
        id: &'static str,
        icon_name: &str,
        name: &'static str,
        active: bool,
    ) -> impl IntoElement {
        let hex = if active { STRONG } else { NORMAL };
        div()
            .id(id)
            .flex()
            .items_center()
            .h(px(28.))
            .px(px(9.))
            .gap(px(7.))
            .rounded(px(5.))
            .when(!active, |page| page.hover(|style| style.bg(color(HOVER))))
            .child(icon(icon_name, 13., hex))
            .child(if active {
                semibold(name, 12.5, hex)
            } else {
                label(name, 13., hex)
            })
    }

    fn navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: Vec<_> = (0..self.tabs.len())
            .map(|index| self.tab(index, cx))
            .collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(40.))
            .bg(color(BAR))
            .border_b_1()
            .border_color(color(BAR_LINE))
            .child(space(px(11.)))
            .child(self.page("home", "home-outline", "Home", false))
            .child(space(px(5.)))
            .child(self.page("editor", "code-tags", "Editor", true))
            .child(space(px(5.)))
            .child(self.page("online", "earth", "Online", false))
            .child(space(px(8.)))
            .child(div().flex_none().w(px(1.)).h_full().bg(color(BAR_LINE)))
            .child(space(px(6.)))
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .items_center()
                    .min_w_0()
                    .h_full()
                    .gap(px(2.))
                    .overflow_x_scroll()
                    .children(tabs),
            )
            .child(space(px(4.)))
            .child(
                icon_button("new-tab", "plus", 24., 15., NORMAL)
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx))),
            )
    }

    fn tab(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[index];
        let active = index == self.active;
        let dirty = tab.buffer.read(cx).is_dirty();
        let group = SharedString::from(format!("tab-{index}"));
        div()
            .id(("tab", index))
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(px(30.))
            .pl(px(11.))
            .pr(px(4.))
            .gap(px(3.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(active, |tab| {
                tab.bg(color(RAISED)).child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(1.))
                        .right(px(1.))
                        .h(px(2.))
                        .rounded_b(px(3.))
                        .bg(color(0xe18496)),
                )
            })
            .when(!active, |tab| tab.hover(|style| style.bg(color(HOVER))))
            .child(label(tab.name(), 12., if active { STRONG } else { NORMAL }))
            .child(
                div()
                    .id("close")
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(18.))
                    .rounded(px(4.))
                    .hover(|style| style.bg(color(BAR_LINE)))
                    // Unsaved: a dot, which turns into the x under the mouse.
                    .when(dirty, |close| {
                        close.child(
                            div()
                                .absolute()
                                .size(px(6.))
                                .rounded_full()
                                .bg(color(QUIET))
                                .group_hover(group.clone(), |style| style.invisible()),
                        )
                    })
                    .child(
                        div()
                            .when(dirty, |close| {
                                close
                                    .invisible()
                                    .group_hover(group, |style| style.visible())
                            })
                            .child(icon("close", 12., NORMAL)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close(index, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.show(index, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close(index, window, cx)),
            )
            .into_any_element()
    }

    fn pane(&self, tab: &Tab, editor: &Entity<Editor>, cx: &mut Context<Self>) -> impl IntoElement {
        let mut parts: Vec<SharedString> = match &tab.path {
            Some(path) => {
                let home = paths::home_dir();
                let shown = match path.strip_prefix(home) {
                    Ok(rest) => Path::new("~").join(rest),
                    Err(_) => path.clone(),
                };
                shown
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned().into())
                    .collect()
            }
            None => vec![tab.name()],
        };
        let file = parts.pop();
        let crumbs = parts.into_iter().flat_map(|part| {
            [
                label(part, 11., QUIET).into_any_element(),
                icon("chevron-right", 11., QUIET).into_any_element(),
            ]
        });
        let buffer = tab.buffer.read(cx);
        let language = match tab
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
        {
            Some("lua") => "Lua".into(),
            _ => buffer
                .language()
                .map_or("Text".into(), |language| language.name().0),
        };
        let ending = match buffer.line_ending() {
            LineEnding::Unix => "LF",
            LineEnding::Windows => "CRLF",
        };
        let encoding = buffer.encoding().name();
        let position: Point = editor.update(cx, |editor, cx| {
            let snapshot = editor.display_snapshot(cx);
            editor.selections.newest::<Point>(&snapshot).head()
        });
        let position = format!("Ln {}, Col {}", position.row + 1, position.column + 1);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(26.))
                    .pl(px(12.))
                    .gap(px(5.))
                    .overflow_hidden()
                    .bg(color(BAR))
                    .children(crumbs)
                    .children(file.map(|file| label(file, 11., NORMAL))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .bg(color(EDITOR))
                    .cursor(CursorStyle::IBeam)
                    .child(
                        editor
                            .clone()
                            .cached(StyleRefinement::default().absolute().size_full()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(21.))
                    .pb(px(2.))
                    .px(px(11.))
                    .gap(px(8.))
                    .bg(color(BAR))
                    .child(label(language, 10.5, QUIET))
                    .child(tick(11.))
                    .child(label(encoding, 10.5, QUIET))
                    .child(tick(11.))
                    .child(label(ending, 10.5, QUIET))
                    .child(div().flex_1())
                    .child(label(position, 10.5, QUIET)),
            )
    }

    fn panes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panes = div().flex().flex_1().min_h_0();
        if let Some(tab) = self.tabs.get(self.active) {
            for (index, editor) in tab
                .editors
                .iter()
                .take(if self.split { 2 } else { 1 })
                .enumerate()
            {
                if index > 0 {
                    panes = panes.child(div().flex_none().w(px(1.)).h_full().bg(color(0xebe5ec)));
                }
                panes = panes.child(self.pane(tab, editor, cx));
            }
        }
        panes
    }

    fn client_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (dot, name, state): (u32, SharedString, SharedString) = match self.target() {
            Some(client) if client.ready => (READY, client.profile.clone().into(), "Ready".into()),
            Some(client) => (
                WARNING,
                client.profile.clone().into(),
                "Not in a game yet".into(),
            ),
            None if self.clients.is_empty() => {
                (QUIET, "No clients".into(), "Click to refresh".into())
            }
            None => (QUIET, "Client gone".into(), "Pick another".into()),
        };
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .rounded(px(5.))
            .border_1()
            .border_color(color(LINE))
            .bg(color(RAISED))
            .child(
                div()
                    .id("clients")
                    .flex()
                    .items_center()
                    .h_full()
                    .pl(px(10.))
                    .pr(px(8.))
                    .gap(px(4.))
                    .rounded_l(px(4.))
                    .cursor_pointer()
                    .hover(|style| style.bg(color(HOVER)))
                    .child(div().size(px(5.)).rounded_full().bg(color(dot)))
                    .child(space(px(2.)))
                    .child(semibold(name, 11.5, STRONG))
                    .child(label(state, 11.5, NORMAL))
                    .child(space(px(1.)))
                    .child(icon("chevron-down", 13., QUIET))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.link.refresh();
                        this.picker_open = !this.picker_open && !this.clients.is_empty();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("refresh")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h_full()
                    .border_l_1()
                    .border_color(color(LINE))
                    .rounded_r(px(4.))
                    .cursor_pointer()
                    .hover(|style| style.bg(color(HOVER)))
                    .child(icon("refresh", 13., NORMAL))
                    .on_click(cx.listener(|this, _, _, _| this.link.refresh())),
            )
            .when(self.picker_open && !self.clients.is_empty(), |picker| {
                picker.child(deferred(self.client_menu(cx)))
            })
    }

    fn client_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.target().map(|client| client.id.clone());
        let rows: Vec<_> = self
            .clients
            .iter()
            .enumerate()
            .map(|(index, client)| {
                let id = client.id.clone();
                let picked = target.as_ref() == Some(&id);
                div()
                    .id(("client", index))
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|style| style.bg(color(HOVER)))
                    .child(div().size(px(5.)).rounded_full().bg(color(if client.ready {
                        READY
                    } else {
                        WARNING
                    })))
                    .child(semibold(client.profile.clone(), 11.5, STRONG))
                    .child(label(
                        if client.ready {
                            "Ready"
                        } else {
                            "Not in a game yet"
                        },
                        11.5,
                        QUIET,
                    ))
                    .child(div().flex_1())
                    .when(picked, |row| row.child(icon("check", 13., ACCENT)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.target = Some(id.clone());
                        this.picker_open = false;
                        cx.notify();
                    }))
            })
            .collect();
        div()
            .id("client-menu")
            .occlude()
            .absolute()
            .bottom(px(32.))
            .right_0()
            .w(px(240.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .p(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(WHITE))
            .shadow_md()
            .children(rows)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.picker_open = false;
                cx.notify();
            }))
    }

    fn action_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .h(px(43.))
            .pr(px(12.))
            .border_y_1()
            .border_color(color(LINE))
            .child(
                flat("save", "content-save-outline", "Save")
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(space(px(6.)))
            .child(
                flat("copy", "content-copy", "Copy")
                    .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
            )
            .child(space(px(6.)))
            .child(
                flat("clear", "delete-outline", "Clear")
                    .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
            )
            .child(space(px(7.)))
            .child(tick(16.))
            .child(space(px(7.)))
            .child(flat("git", "puzzle", "Git"))
            .child(space(px(6.)))
            .child(flat("showcase", "puzzle", "Showcase"))
            .child(space(px(13.)))
            .child(div().w(px(1.)).h_full().bg(color(LINE)))
            .child(space(px(9.)))
            .child(self.client_picker(cx))
            .child(space(px(8.)))
            .child(
                div()
                    .id("execute")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(88.))
                    .h(px(32.))
                    .gap(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(ACCENT_LINE))
                    .bg(color(RAISED))
                    .cursor_pointer()
                    .hover(|style| style.bg(color(ACCENT_TINT)))
                    .child(icon("play", 13., ACCENT))
                    .child(semibold("Execute", 12., ACCENT))
                    .on_click(cx.listener(|this, _, _, cx| this.execute(cx))),
            )
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor()
            .map_or_else(|| self.focus.clone(), |editor| editor.focus_handle(cx))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let floating = match window.window_decorations() {
            Decorations::Client { tiling } => {
                !tiling.is_tiled() && !window.is_maximized() && !window.is_fullscreen()
            }
            Decorations::Server => false,
        };
        div()
            .id("window")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(UI_FONT)
            .bg(color(WHITE))
            .when(floating, |root| root.rounded(px(8.)))
            .on_action(cx.listener(|this, _: &Save, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &Execute, _, cx| this.execute(cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(
                cx.listener(|this, _: &CloseTab, window, cx| this.close(this.active, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleSplit, window, cx| this.toggle_split(window, cx)),
            )
            .child(self.title_bar(window, cx))
            .child(self.navigation(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().relative().flex_none().w(px(233.)).h_full().child(
                            self.sidebar
                                .clone()
                                .cached(StyleRefinement::default().absolute().size_full()),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.panes(cx))
                            .child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .h(px(165.))
                                    .border_t_1()
                                    .border_color(color(0xecf0f4))
                                    .child(
                                        self.output.clone().cached(
                                            StyleRefinement::default().absolute().size_full(),
                                        ),
                                    ),
                            ),
                    ),
            )
            .child(self.action_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_end()
                    .h(px(25.))
                    .pr(px(10.))
                    .child(label("relapse-ide", 11., NORMAL)),
            )
    }
}
