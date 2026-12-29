// SPDX-License-Identifier: GPL-3.0-or-later
//! The window: title bar, navigation and tabs, editors and action bar.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use editor::{Editor, EditorEvent, SelectionEffects, actions as editing};
use gpui::{
    AnyElement, App, ClipboardItem, Context, CursorStyle, Decorations, DragMoveEvent, Empty,
    Entity, EntityId, ExternalPaths, FocusHandle, Focusable, MouseButton, MouseDownEvent,
    PathPromptOptions, PromptLevel, SharedString, StyleRefinement, Subscription, Task,
    TaskExt as _, Window, WindowBounds, actions, deferred, div, prelude::*, px,
};
use language::{Bias, Buffer, BufferEvent, DiskState, LineEnding, Point};
use project::Project;
use relapse_sdk::{
    discovery,
    link::{Event, Link},
};
use search::{BufferSearchBar, buffer_search::Deploy};
use smol::channel::Receiver;
use ui::Tooltip;
use workspace::ToolbarItemView as _;

use crate::{
    accounts::{Accounts, AccountsEvent},
    home::home,
    jump,
    look::*,
    luau_lsp::{LuauLsp, Said},
    menu::{HasMenu, Menu},
    outline::{self, Function, Outline, OutlineEvent},
    output::{self, GoTo, Output, Shown},
    palette::{Choice, Command, Palette, PaletteEvent},
    prefs::{self, Prefs},
    problems::{self, Problem},
    settings_page::{SettingsEvent, SettingsPage, swap_look, zoom},
    sidebar::{Sidebar, SidebarEvent, file_name},
    state::{SavedTab, State},
    suggest,
};

actions!(
    relapse_ide,
    [
        Save,
        Execute,
        NewTab,
        OpenFile,
        OpenFolder,
        CloseTab,
        ReopenTab,
        NextTab,
        PreviousTab,
        ToggleSplit,
        FindFile,
        GoToLine,
        GoToFunction,
        Settings,
        Bigger,
        Smaller,
        NormalSize,
        OpenPalette,
        JumpHints,
    ]
);

/// The palette's list, in the order it is shown.
static COMMANDS: &[Command] = &[
    Command {
        icon: "file-plus-outline",
        title: "New script",
        detail: "Open a blank editor tab",
        run: |shell, window, cx| shell.new_tab(window, cx),
    },
    Command {
        icon: "content-save-outline",
        title: "Save file",
        detail: "Save the focused editor tab",
        run: |shell, window, cx| shell.save_active(window, cx),
    },
    Command {
        icon: "play",
        title: "Execute script",
        detail: "Run the focused editor content",
        run: |shell, _, cx| shell.execute(cx),
    },
    Command {
        icon: "home-outline",
        title: "Home",
        detail: "Ways to start, and the last scripts",
        run: |shell, window, cx| shell.show_home(window, cx),
    },
    Command {
        icon: "cog-outline",
        title: "Open settings",
        detail: "Text size, theme, scripts folder",
        run: |shell, window, cx| shell.toggle_settings(window, cx),
    },
    Command {
        icon: "view-agenda-outline",
        title: "Toggle split editors",
        detail: "Show or hide the second editor pane",
        run: |shell, window, cx| shell.toggle_split(window, cx),
    },
    Command {
        icon: "alert-circle-outline",
        title: "Toggle problems panel",
        detail: "Show diagnostics",
        run: |shell, _, cx| shell.toggle_output(output::Page::Problems, cx),
    },
    Command {
        icon: "console",
        title: "Toggle output console",
        detail: "Show editor and runtime messages",
        run: |shell, _, cx| shell.toggle_output(output::Page::Output, cx),
    },
    Command {
        icon: "rabbit-variant",
        title: "Vim jump hints",
        detail: "Show easymotion-style jump hints",
        run: |shell, window, cx| shell.start_jump(window, cx),
    },
    Command {
        icon: "code-braces",
        title: "Surround selection",
        detail: "Wrap selection in double quotes",
        run: |shell, window, cx| shell.surround(window, cx),
    },
    Command {
        icon: "magnify",
        title: "Find",
        detail: "Search in the focused script",
        run: |shell, window, cx| shell.search(&Deploy::find(), window, cx),
    },
    Command {
        icon: "find-replace",
        title: "Replace",
        detail: "Search and replace in the focused script",
        run: |shell, window, cx| shell.search(&Deploy::replace(), window, cx),
    },
    Command {
        icon: "format-list-numbered",
        title: "Go to line",
        detail: "Jump to a line number",
        run: |shell, window, cx| shell.ask_line(shell.pane, window, cx),
    },
    Command {
        icon: "function-variant",
        title: "Go to function",
        detail: "List the functions of the focused script",
        run: |shell, window, cx| shell.open_outline(shell.pane, window, cx),
    },
    Command {
        icon: "comment-outline",
        title: "Toggle comment",
        detail: "Comment the selected lines out, or back in",
        run: |shell, window, cx| {
            if let Some(editor) = shell.editor().cloned() {
                editor.update(cx, |editor, cx| {
                    editor.toggle_comments(&Default::default(), window, cx)
                });
            }
        },
    },
    Command {
        icon: "file-document-outline",
        title: "Open file",
        detail: "Pick a script from anywhere",
        run: |shell, window, cx| shell.ask_open(window, cx),
    },
    Command {
        icon: "folder-outline",
        title: "Open folder",
        detail: "Show another folder in the sidebar",
        run: |shell, window, cx| shell.ask_folder(window, cx),
    },
    Command {
        icon: "folder-outline",
        title: "Open scripts folder",
        detail: "Go back to your scripts in the sidebar",
        run: |shell, _, cx| {
            shell
                .sidebar
                .update(cx, |sidebar, cx| sidebar.open_folder(None, cx))
        },
    },
    Command {
        icon: "close",
        title: "Close tab",
        detail: "Close the focused editor tab",
        run: |shell, window, cx| {
            if let Some(id) = shell.active().map(Tab::id) {
                shell.close(id, window, cx);
            }
        },
    },
    Command {
        icon: "history",
        title: "Reopen closed tab",
        detail: "Bring the last closed file back",
        run: |shell, window, cx| shell.reopen(window, cx),
    },
    Command {
        icon: "content-copy",
        title: "Copy script",
        detail: "Copy the whole focused script",
        run: |shell, _, cx| shell.copy(cx),
    },
    Command {
        icon: "account-multiple-outline",
        title: "Accounts",
        detail: "Choose where scripts run, launch, stop and join games",
        run: |shell, window, cx| shell.open_accounts(window, cx),
    },
    Command {
        icon: "play",
        title: "Launch all accounts",
        detail: "One after another, into the same game",
        run: |shell, window, cx| {
            shell.open_accounts(window, cx);
            shell
                .accounts
                .update(cx, |accounts, cx| accounts.launch_all(window, cx));
        },
    },
    Command {
        icon: "stop",
        title: "Stop all accounts",
        detail: "Close every running game",
        run: |shell, window, cx| {
            shell
                .accounts
                .update(cx, |accounts, cx| accounts.stop_all(window, cx))
        },
    },
    Command {
        icon: "theme-light-dark",
        title: "Switch theme",
        detail: "Change between light and dark",
        run: |_, _, cx| swap_look(cx),
    },
];

/// Jump hints being shown.
struct Jump {
    editor: Entity<Editor>,
    targets: Vec<jump::Target>,
    typed: String,
    _events: [Subscription; 2],
}

fn cursor(editor: &Entity<Editor>, cx: &mut App) -> Point {
    editor.update(cx, |editor, cx| {
        let snapshot = editor.display_snapshot(cx);
        editor.selections.newest::<Point>(&snapshot).head()
    })
}

/// The output with only its two titles showing.
const CLOSED_OUTPUT: f32 = 34.;

struct Tab {
    buffer: Entity<Buffer>,
    /// Tells tabs without a file apart.
    number: usize,
    /// One for each pane, made the first time it's shown there.
    editors: [Option<Entity<Editor>>; 2],
    /// Where the cursor and the scrolling were before the restart.
    place: Option<((u32, u32), f64)>,
    functions: Rc<[Function]>,
    _events: Subscription,
}

impl Tab {
    fn id(&self) -> EntityId {
        self.buffer.entity_id()
    }

    /// Asked for each time: it changes when the file is renamed.
    fn path(&self, cx: &App) -> Option<PathBuf> {
        Some(self.buffer.read(cx).file()?.as_local()?.abs_path(cx))
    }

    fn name(&self, cx: &App) -> SharedString {
        match self.path(cx) {
            Some(path) => file_name(&path),
            None if self.number > 1 => format!("Untitled {}", self.number).into(),
            None => "Untitled".into(),
        }
    }

    fn file_gone(&self, cx: &App) -> bool {
        let buffer = self.buffer.read(cx);
        buffer
            .file()
            .is_some_and(|file| matches!(file.disk_state(), DiskState::Deleted))
    }

    /// Has text that isn't in a file.
    fn unsaved(&self, cx: &App) -> bool {
        let buffer = self.buffer.read(cx);
        buffer.is_dirty() || (self.file_gone(cx) && !buffer.is_empty())
    }
}

struct Pane {
    /// The tab it shows.
    tab: EntityId,
    search: Entity<BufferSearchBar>,
    /// The editor the search bar looks in.
    searched: Option<EntityId>,
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Editor,
    Settings,
}

/// The lines between the parts of the window.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Sidebar,
    Output,
    Split,
}

/// Being dragged.
struct DraggedEdge(Edge);
struct DraggedTab(EntityId, SharedString);

struct TabGhost(SharedString);

impl Render for TabGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(11.))
            .py(px(6.))
            .rounded(px(4.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(RAISED))
            .font_family(UI_FONT)
            .child(label(self.0.clone(), 11., STRONG))
    }
}

struct LineBox {
    pane: usize,
    field: Entity<Editor>,
    _events: Subscription,
}

/// The open list of functions.
struct OpenOutline {
    pane: usize,
    list: Entity<Outline>,
    _events: Subscription,
}

pub struct Shell {
    project: Entity<Project>,
    tabs: Vec<Tab>,
    /// One, or two when split.
    panes: Vec<Pane>,
    /// The pane that has or last had the cursor. Save, Execute and the rest work on its tab.
    pane: usize,
    page: Page,
    closed: Vec<PathBuf>,
    sidebar: Entity<Sidebar>,
    output: Entity<Output>,
    settings: Entity<SettingsPage>,
    line_box: Option<LineBox>,
    outline: Option<OpenOutline>,
    /// Whether the list of functions was open when its button was pressed.
    outline_was_open: bool,
    lsp: Entity<LuauLsp>,
    menu: Option<Menu>,
    sidebar_width: f32,
    output_height: f32,
    /// How high it was before it was closed.
    open_output: f32,
    palette: Option<Entity<Palette>>,
    jump: Option<Jump>,
    split_share: f32,
    link: Rc<Link>,
    accounts: Entity<Accounts>,
    /// Whether the accounts panel was open when its button was pressed.
    accounts_were_open: bool,
    focus: FocusHandle,
    window: ((f32, f32), bool),
    /// The tabs of the last start are still being opened: nothing may be remembered yet.
    restoring: bool,
    remembering: Option<Task<()>>,
}

impl HasMenu for Shell {
    fn menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
}

impl Shell {
    pub fn new(
        project: Entity<Project>,
        state: State,
        files: Vec<PathBuf>,
        more_files: Receiver<Vec<PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Zed's parts (menus, search bar) measure in this.
        window.set_rem_size(px(14.));
        let scripts = prefs::scripts_folder(cx);
        let sidebar = cx.new(|cx| Sidebar::new(project.clone(), scripts, &state, window, cx));
        cx.subscribe_in(&sidebar, window, Self::on_sidebar).detach();
        let output = cx.new(|cx| Output::new(window, cx));
        cx.subscribe_in(&output, window, |this, _, GoTo(buffer, at), window, cx| {
            this.go_to(buffer.entity_id(), *at, window, cx)
        })
        .detach();
        cx.subscribe(&output, |this, _, _: &Shown, cx| this.open_output(cx))
            .detach();
        let settings = cx.new(|_| SettingsPage);
        cx.subscribe(&settings, |this, _, event, cx| match event {
            SettingsEvent::ScriptsFolder => {
                let folder = prefs::scripts_folder(cx);
                this.sidebar
                    .update(cx, |sidebar, cx| sidebar.set_scripts(folder, cx));
            }
            SettingsEvent::Problems => {
                for tab in &this.tabs {
                    Self::check(&tab.buffer, cx);
                }
            }
            SettingsEvent::Failed(text) => this.say("error", text, cx),
        })
        .detach();
        let (link, events) = Link::start(
            std::env::var_os("RELAPSE_IDE_SOCKET_DIR")
                .unwrap_or_else(|| discovery::DIRECTORY.into())
                .into(),
        );
        let link = Rc::new(link);
        let accounts = cx.new(|cx| Accounts::new(link.clone(), state.run_on.clone(), window, cx));
        cx.observe(&accounts, |this, accounts, cx| {
            // The first game that gets the scripts also tells what is in it.
            let game = accounts.read(cx).targets().0.into_iter().next();
            let game = game.map(|game| (this.link.lookups(), game));
            this.lsp.update(cx, |lsp, _| lsp.set_game(game));
            cx.notify()
        })
        .detach();
        let lsp = cx.new(LuauLsp::new);
        cx.subscribe(&lsp, |this, _, Said(level, text), cx| {
            this.say(level, text, cx)
        })
        .detach();
        cx.subscribe_in(
            &accounts,
            window,
            |this, accounts, event, window, cx| match event {
                AccountsEvent::Say(level, text) => this.say(level, text, cx),
                AccountsEvent::Ticked => this.remember(cx),
                AccountsEvent::Closed => {
                    let focus = accounts.focus_handle(cx);
                    if focus.contains_focused(window, cx) || window.focused(cx).is_none() {
                        window.focus(&this.focus, cx);
                    }
                }
            },
        )
        .detach();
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
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(files) = more_files.recv().await {
                let shown = this.update_in(cx, |this, window, cx| {
                    window.activate_window();
                    for file in files {
                        this.open(file, window, cx);
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            prefs::follow_system(window.appearance(), cx)
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| this.measure(window, cx))
            .detach();
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.remember_now(cx)).ok();
            true
        });
        let focus = cx.focus_handle();
        // A click on an empty spot of the window: the cursor stays in the code.
        cx.on_focus(&focus, window, |this, window, cx| {
            if this.page == Page::Editor {
                this.focus_editor(window, cx);
            }
        })
        .detach();
        let mut this = Self {
            project,
            tabs: Vec::new(),
            panes: Vec::new(),
            pane: 0,
            page: Page::Editor,
            closed: Vec::new(),
            sidebar,
            output,
            settings,
            line_box: None,
            outline: None,
            outline_was_open: false,
            lsp,
            menu: None,
            sidebar_width: state.sidebar,
            output_height: state.output,
            open_output: if state.output > CLOSED_OUTPUT + 20. {
                state.output
            } else {
                State::default().output
            },
            palette: None,
            jump: None,
            split_share: state.split,
            link,
            accounts,
            accounts_were_open: false,
            focus,
            window: (state.window, state.maximized),
            restoring: true,
            remembering: None,
        };
        this.restore(state, files, window, cx);
        this
    }

    // From the last start and for the next one

    fn restore(
        &mut self,
        state: State,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blank = |tab: &SavedTab| {
            tab.path.is_none() && tab.unsaved.as_ref().is_none_or(|text| text.is_empty())
        };
        let mut saved_tabs = state.tabs;
        if cx.global::<Prefs>().home && saved_tabs.iter().all(blank) {
            saved_tabs.clear();
            if files.is_empty() {
                self.page = Page::Home;
            }
        }
        cx.spawn_in(window, async move |this, cx| {
            let mut opened = Vec::new();
            for saved in saved_tabs {
                let buffer = match &saved.path {
                    Some(path) if saved.unsaved.is_none() && !path.is_file() => None,
                    Some(path) => {
                        let buffer = this.update(cx, |this, cx| {
                            this.project
                                .update(cx, |project, cx| project.open_local_buffer(path, cx))
                        })?;
                        match buffer.await {
                            Ok(buffer) => Some(buffer),
                            Err(error) => {
                                log::error!("{}: {error:#}", path.display());
                                // Its unsaved text must not go down with it.
                                match saved.unsaved {
                                    Some(_) => Some(this.update(cx, |this, cx| this.blank(cx))?),
                                    None => None,
                                }
                            }
                        }
                    }
                    None => Some(this.update(cx, |this, cx| this.blank(cx))?),
                };
                opened.push(buffer.map(|buffer| (buffer, saved)));
            }
            this.update_in(cx, |this, window, cx| {
                let mut ids = Vec::new();
                for tab in opened {
                    ids.push(tab.map(|(buffer, saved)| this.restore_tab(buffer, saved, cx)));
                }
                for id in state.panes.iter().take(2) {
                    if let Some(Some(id)) = ids.get(*id) {
                        this.add_pane(*id, window, cx);
                    }
                }
                if this.panes.is_empty()
                    && let Some(tab) = this.tabs.first()
                {
                    this.add_pane(tab.id(), window, cx);
                }
                this.restoring = false;
                if this.tabs.is_empty() && files.is_empty() {
                    this.nothing_open(window, cx);
                } else {
                    this.focus_editor(window, cx);
                }
                for file in files {
                    this.open(file, window, cx);
                }
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    fn restore_tab(
        &mut self,
        buffer: Entity<Buffer>,
        saved: SavedTab,
        cx: &mut Context<Self>,
    ) -> EntityId {
        if let Some(text) = saved.unsaved {
            buffer.update(cx, |buffer, cx| {
                let written = buffer
                    .saved_mtime()
                    .and_then(|time| time.to_seconds_and_nanos_for_persistence());
                buffer.set_text(text, cx);
                buffer.finalize_last_transaction();
                // The file was written since: saving asks first.
                if buffer.file().is_some() && written != saved.written {
                    buffer.set_conflict();
                }
            });
        }
        let id = self.add_tab(buffer, cx);
        if let Some(tab) = self.tabs.last_mut() {
            tab.place = Some((saved.cursor, saved.scroll));
        }
        id
    }

    /// Remembers everything within a second.
    fn remember(&mut self, cx: &mut Context<Self>) {
        if self.restoring || self.remembering.is_some() {
            return;
        }
        self.remembering = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let Ok(state) = this.update(cx, |this, cx| {
                this.remembering = None;
                this.state(cx)
            }) else {
                return;
            };
            cx.background_spawn(async move {
                if let Err(error) = state.save() {
                    log::error!("session: {error:#}");
                }
            })
            .detach();
        }));
    }

    fn remember_now(&mut self, cx: &mut Context<Self>) {
        if self.restoring {
            return;
        }
        self.remembering = None;
        if let Err(error) = self.state(cx).save() {
            log::error!("session: {error:#}");
        }
    }

    fn state(&self, cx: &mut Context<Self>) -> State {
        let mut state = State {
            window: self.window.0,
            maximized: self.window.1,
            sidebar: self.sidebar_width,
            output: self.output_height,
            split: self.split_share,
            run_on: self.accounts.read(cx).run_on(),
            ..Default::default()
        };
        self.sidebar.read(cx).remember(&mut state);
        for tab in &self.tabs {
            let unsaved = tab.unsaved(cx);
            let path = tab.path(cx);
            // An empty new tab isn't worth keeping, unless it's on show.
            let buffer = tab.buffer.read(cx);
            let written = buffer
                .saved_mtime()
                .and_then(|time| time.to_seconds_and_nanos_for_persistence());
            // Known to be older than the file: it still is after a restart.
            let written = written.filter(|_| !buffer.has_conflict());
            let text = unsaved.then(|| buffer.text());
            let shown = self
                .panes
                .iter()
                .position(|pane| pane.tab == tab.id())
                .unwrap_or(0);
            let editor = tab.editors[shown]
                .as_ref()
                .or(tab.editors.iter().flatten().next());
            let (cursor, scroll) = match editor {
                Some(editor) => editor.update(cx, |editor, cx| {
                    let snapshot = editor.display_snapshot(cx);
                    let head = editor.selections.newest::<Point>(&snapshot).head();
                    ((head.row, head.column), editor.scroll_position(cx).y)
                }),
                None => tab.place.unwrap_or_default(),
            };
            state.tabs.push(SavedTab {
                path,
                unsaved: text,
                written,
                cursor,
                scroll,
            });
        }
        state.panes = self
            .panes
            .iter()
            .filter_map(|pane| self.tabs.iter().position(|tab| tab.id() == pane.tab))
            .collect();
        state
    }

    fn measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => {
                ((bounds.size.width.into(), bounds.size.height.into()), false)
            }
            _ => (self.window.0, true),
        };
        self.remember(cx);
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_now(cx);
        window.remove_window();
    }

    fn on_sidebar(
        &mut self,
        _: &Entity<Sidebar>,
        event: &SidebarEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SidebarEvent::Open(path) => self.open(path.clone(), window, cx),
            SidebarEvent::OpenAside(path) => {
                self.other_pane(window, cx);
                self.open(path.clone(), window, cx);
            }
            SidebarEvent::Execute(path) => self.execute_file(path.clone(), cx),
            SidebarEvent::SaveAs {
                buffer,
                path,
                close,
            } => self.save_as(buffer.clone(), path.clone(), *close, window, cx),
            SidebarEvent::AskFolder => self.ask_folder(window, cx),
            SidebarEvent::Say(text) => self.say("error", text, cx),
            SidebarEvent::Leave => self.focus_editor(window, cx),
            SidebarEvent::Changed => {
                self.remember(cx);
                // Home shows its files.
                cx.notify();
            }
        }
    }

    // Tabs

    /// A file in a tab, or a folder in the sidebar.
    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_dir() {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.open_folder(Some(path), cx));
            if self.tabs.is_empty() && self.page == Page::Editor {
                self.nothing_open(window, cx);
            }
            return;
        }
        self.leave_settings();
        let known = self
            .tabs
            .iter()
            .find(|tab| tab.path(cx).as_ref() == Some(&path));
        if let Some(id) = known.map(Tab::id) {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.opened(&path, cx));
            self.show(id, window, cx);
            return;
        }
        if !path.is_file() {
            self.say(
                "warn",
                &format!("{} isn't there any more.", path.display()),
                cx,
            );
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.forget(&path, cx));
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
                    let id = this.add_tab(buffer, cx);
                    this.show(id, window, cx);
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

    pub fn ask_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_paths(false, window, cx);
    }

    pub fn ask_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_paths(true, window, cx);
    }

    fn ask_paths(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        this.open(path, window, cx);
                    }
                }
                Ok(Err(error)) => {
                    let what = if folder { "folder" } else { "file" };
                    this.say("error", &format!("Can't ask for a {what}: {error:#}"), cx)
                }
                _ => {}
            })
        })
        .detach_and_log_err(cx);
    }

    /// An empty script without a file.
    fn blank(&mut self, cx: &mut Context<Self>) -> Entity<Buffer> {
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
        buffer
    }

    pub fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Editor;
        let buffer = self.blank(cx);
        let id = self.add_tab(buffer, cx);
        self.show(id, window, cx);
    }

    fn add_tab(&mut self, buffer: Entity<Buffer>, cx: &mut Context<Self>) -> EntityId {
        let id = buffer.entity_id();
        if self.tabs.iter().any(|tab| tab.id() == id) {
            return id;
        }
        let number = (1..)
            .find(|number| {
                !self
                    .tabs
                    .iter()
                    .any(|tab| tab.number == *number && tab.path(cx).is_none())
            })
            .unwrap_or(1);
        let events = cx.subscribe(
            &buffer,
            |this, buffer, event: &BufferEvent, cx| match event {
                BufferEvent::Edited { .. } => this.remember(cx),
                BufferEvent::DirtyChanged | BufferEvent::Saved | BufferEvent::Reloaded => {
                    this.remember(cx);
                    cx.notify();
                }
                BufferEvent::FileHandleChanged => {
                    if buffer.read(cx).has_conflict() {
                        this.warn_of_change(buffer, cx);
                    }
                    this.remember(cx);
                    cx.notify();
                }
                BufferEvent::Reparsed | BufferEvent::LanguageChanged(_) => {
                    this.lsp.update(cx, |lsp, cx| lsp.changed(&buffer, cx));
                    Self::check(&buffer, cx)
                }
                BufferEvent::DiagnosticsUpdated => this.list_problems(cx),
                _ => {}
            },
        );
        self.lsp.update(cx, |lsp, cx| lsp.changed(&buffer, cx));
        Self::check(&buffer, cx);
        self.tabs.push(Tab {
            buffer,
            number,
            editors: [None, None],
            place: None,
            functions: Rc::new([]),
            _events: events,
        });
        self.remember(cx);
        id
    }

    fn warn_of_change(&self, buffer: Entity<Buffer>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // Our own save looks like this too, until it's done.
            cx.background_executor().timer(Duration::from_secs(1)).await;
            this.update(cx, |this, cx| {
                let Some(tab) = this.tab(buffer.entity_id()) else {
                    return;
                };
                if buffer.read(cx).has_conflict() {
                    let text = format!(
                        "{} was changed by another program. Your unsaved text is still here; saving asks which one to keep.",
                        tab.name(cx)
                    );
                    this.say("warn", &text, cx);
                }
            })
        })
        .detach_and_log_err(cx);
    }

    fn tab(&self, id: EntityId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id() == id)
    }

    /// The tab in the pane with the cursor.
    fn active(&self) -> Option<&Tab> {
        self.tab(self.panes.get(self.pane)?.tab)
    }

    fn editor(&self) -> Option<&Entity<Editor>> {
        self.active()?.editors[self.pane].as_ref()
    }

    fn add_pane(&mut self, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let languages = self.project.read(cx).languages().clone();
        self.panes.push(Pane {
            tab,
            search: cx.new(|cx| BufferSearchBar::new(Some(languages), window, cx)),
            searched: None,
        });
        self.make_editors(window, cx);
    }

    /// Shows a tab in the pane with the cursor.
    fn show(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Editor;
        match self.panes.get_mut(self.pane) {
            Some(pane) => pane.tab = id,
            None => {
                self.pane = 0;
                self.add_pane(id, window, cx);
            }
        }
        self.make_editors(window, cx);
        self.focus_editor(window, cx);
        self.remember(cx);
        cx.notify();
    }

    fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match self.editor() {
            Some(editor) if self.page == Page::Editor => editor.focus_handle(cx),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    // Home

    /// After the last tab is closed, and at the start without any.
    fn nothing_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panes.clear();
        self.pane = 0;
        self.line_box = None;
        if cx.global::<Prefs>().home {
            self.show_home(window, cx);
            self.remember(cx);
        } else {
            self.new_tab(window, cx);
        }
    }

    fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Home;
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn show_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            self.new_tab(window, cx);
        } else {
            self.page = Page::Editor;
            self.focus_editor(window, cx);
            cx.notify();
        }
    }

    fn leave_settings(&mut self) {
        if self.page == Page::Settings {
            self.page = if self.tabs.is_empty() {
                Page::Home
            } else {
                Page::Editor
            };
        }
    }

    pub fn toggle_home_at_start(&mut self, cx: &mut Context<Self>) {
        self.settings.update(cx, |settings, cx| {
            settings.change(cx, |prefs| prefs.home = !prefs.home)
        });
        cx.notify();
    }

    fn make_editors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in 0..self.panes.len() {
            let id = self.panes[side].tab;
            let Some(index) = self.tabs.iter().position(|tab| tab.id() == id) else {
                continue;
            };
            if self.tabs[index].editors[side].is_none() {
                let editor = self.new_editor(index, side, window, cx);
                self.tabs[index].editors[side] = Some(editor);
            }
            let Some(editor) = self.tabs[index].editors[side].clone() else {
                continue;
            };
            let pane = &mut self.panes[side];
            if pane.searched != Some(editor.entity_id()) {
                pane.searched = Some(editor.entity_id());
                pane.search.update(cx, |search, cx| {
                    search.set_active_pane_item(Some(&editor), window, cx);
                });
            }
        }
    }

    fn new_editor(
        &mut self,
        index: usize,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Editor> {
        let tab = &self.tabs[index];
        let editor = cx.new(|cx| {
            Editor::for_buffer(tab.buffer.clone(), Some(self.project.clone()), window, cx)
        });
        // The line and column are drawn outside the editor.
        cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::SelectionsChanged { .. }) {
                this.remember(cx);
                cx.notify();
            }
        })
        .detach();
        let focus = editor.focus_handle(cx);
        let id = editor.entity_id();
        cx.on_focus_in(&focus, window, move |this, _, cx| {
            // Asked again: closing a split moves editors to the other side.
            let side = this.tabs.iter().find_map(|tab| {
                tab.editors
                    .iter()
                    .position(|editor| editor.as_ref().map(Entity::entity_id) == Some(id))
            });
            if let Some(side) = side
                && side < this.panes.len()
                && this.pane != side
            {
                this.pane = side;
                cx.notify();
            }
        })
        .detach();
        let place = tab.place.filter(|_| side == 0 || tab.editors[0].is_none());
        editor.update(cx, |editor, cx| {
            editor.set_top_padding(8. / 18., window, cx);
            suggest::attach(&self.lsp, editor);
            editor.set_custom_context_menu(|editor, _, window, cx| {
                let focus = editor.focus_handle(cx);
                Some(ui::ContextMenu::build(window, cx, |menu, _, _| {
                    menu.context(focus)
                        .spacing(ui::ListItemSpacing::Sparse)
                        .action("Execute", Box::new(Execute))
                        .separator()
                        .action("Cut", Box::new(editing::Cut))
                        .action("Copy", Box::new(editing::Copy))
                        .action("Paste", Box::new(editing::Paste))
                        .separator()
                        .action("Select all", Box::new(editing::SelectAll))
                        .action("Comment out", Box::new(editing::ToggleComments::default()))
                        .action("Find", Box::new(search::buffer_search::Deploy::find()))
                        .action("Go to line", Box::new(GoToLine))
                }))
            });
            if let Some(((row, column), scroll)) = place {
                let snapshot = editor.buffer().read(cx).snapshot(cx);
                let at = snapshot.clip_point(Point::new(row, column), Bias::Left);
                editor.change_selections(SelectionEffects::no_scroll(), window, cx, |selections| {
                    selections.select_ranges([at..at])
                });
                editor.set_scroll_position(gpui::point(0., scroll), window, cx);
            }
        });
        editor
    }

    fn go_to(&mut self, id: EntityId, at: Point, window: &mut Window, cx: &mut Context<Self>) {
        self.show(id, window, cx);
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| {
                editor.go_to_singleton_buffer_point(at, window, cx)
            });
        }
    }

    fn step(&mut self, by: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get(self.pane) else {
            return;
        };
        if let Some(index) = self.tabs.iter().position(|tab| tab.id() == pane.tab) {
            let next = self.tabs[(index + by) % self.tabs.len()].id();
            self.show(next, window, cx);
        }
    }

    fn move_tab(&mut self, id: EntityId, onto: EntityId, cx: &mut Context<Self>) {
        let place = |id| self.tabs.iter().position(|tab| tab.id() == id);
        if let (Some(from), Some(to)) = (place(id), place(onto)) {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
            self.remember(cx);
            cx.notify();
        }
    }

    fn close(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(id) else { return };
        if !tab.unsaved(cx) {
            self.remove_tab(id, window, cx);
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Save {} before closing it?", tab.name(cx)),
            Some("Its last changes aren't in a file yet."),
            &["Save", "Don't save", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(0) => this.save(id, true, window, cx),
                Ok(1) => this.remove_tab(id, window, cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn remove_tab(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id() == id) else {
            return;
        };
        if let Some(path) = self.tabs[index].path(cx) {
            self.closed.retain(|closed| closed != &path);
            self.closed.push(path);
        }
        self.tabs.remove(index);
        self.list_problems(cx);
        if self.tabs.is_empty() {
            self.nothing_open(window, cx);
            return;
        }
        let next = self.tabs[index.min(self.tabs.len() - 1)].id();
        for pane in &mut self.panes {
            if pane.tab == id {
                pane.tab = next;
            }
        }
        self.make_editors(window, cx);
        self.focus_editor(window, cx);
        self.remember(cx);
        cx.notify();
    }

    fn close_others(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let others: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| tab.id() != id && !tab.unsaved(cx))
            .map(Tab::id)
            .collect();
        for other in others {
            self.remove_tab(other, window, cx);
        }
        self.show(id, window, cx);
    }

    fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.closed.pop() {
            self.open(path, window, cx);
        }
    }

    fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        self.page = Page::Editor;
        self.line_box = None;
        if self.panes.len() == 2 {
            // The pane with the cursor stays.
            if self.pane == 1 {
                for tab in &mut self.tabs {
                    tab.editors.swap(0, 1);
                }
            }
            let kept = self.panes.swap_remove(self.pane);
            self.panes = vec![kept];
            self.pane = 0;
        } else if let Some(pane) = self.panes.first() {
            self.add_pane(pane.tab, window, cx);
            self.pane = 1;
        }
        self.make_editors(window, cx);
        self.focus_editor(window, cx);
        self.remember(cx);
        cx.notify();
    }

    /// Moves to the other pane, making it if needed.
    fn other_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() == 2 {
            self.pane = 1 - self.pane;
        } else {
            self.toggle_split(window, cx);
        }
    }

    fn tab_menu(
        &mut self,
        id: EntityId,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else { return };
        let path = tab.path(cx);
        let me = cx.entity();
        let execute = window.handler_for(&me, move |this, _, cx| this.execute_tab(id, cx));
        let close = window.handler_for(&me, move |this, window, cx| this.close(id, window, cx));
        let others = window.handler_for(&me, move |this, window, cx| {
            this.close_others(id, window, cx)
        });
        let aside = window.handler_for(&me, move |this, window, cx| {
            this.other_pane(window, cx);
            this.show(id, window, cx);
        });
        let many = self.tabs.len() > 1;
        self.open_menu(event.position, window, cx, move |menu| {
            menu.entry("Execute", None, execute)
                .separator()
                .entry("Close", Some(Box::new(CloseTab)), close)
                .when(many, |menu| {
                    menu.entry("Close other saved tabs", None, others)
                })
                .separator()
                .entry("Open to the side", None, aside)
                .when_some(path, |menu, path| {
                    let shown = path.clone();
                    menu.separator()
                        .entry("Copy path", None, move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                path.to_string_lossy().into(),
                            ))
                        })
                        .entry("Show in file manager", None, move |_, cx| {
                            cx.reveal_path(&shown)
                        })
                })
        });
    }

    // Problems

    /// Finds the syntax errors and the functions.
    fn check(buffer: &Entity<Buffer>, cx: &mut Context<Self>) {
        let snapshot = buffer.read(cx).snapshot();
        let wanted = cx.global::<Prefs>().problems
            && snapshot
                .language()
                .is_some_and(|language| language.name().as_ref() == "Luau");
        let buffer = buffer.downgrade();
        cx.spawn(async move |this, cx| {
            let version = snapshot.version().clone();
            let had = snapshot.has_diagnostics();
            let (found, functions) = cx
                .background_spawn(async move {
                    let found = problems::check(&snapshot, wanted);
                    (found, outline::functions(&snapshot))
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(buffer) = buffer.upgrade() else {
                    return;
                };
                if buffer.read(cx).version() != version {
                    return;
                }
                let id = buffer.entity_id();
                if let Some(tab) = this.tabs.iter_mut().find(|tab| tab.id() == id)
                    && *tab.functions != *functions
                {
                    tab.functions = functions.into();
                    cx.notify();
                }
                if !found.is_empty() || had {
                    problems::set(&buffer, found, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn list_problems(&mut self, cx: &mut Context<Self>) {
        let found: Vec<Problem> = self
            .tabs
            .iter()
            .flat_map(|tab| problems::list(&tab.buffer, tab.name(cx), cx))
            .collect();
        self.output
            .update(cx, |output, cx| output.set_problems(found, cx));
        cx.notify();
    }

    // Go to line

    fn ask_line(&mut self, pane: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() <= pane {
            return;
        }
        let field = text_field("Line, or line:column", 11., window, cx);
        let events = cx.subscribe(&field, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::Blurred) {
                this.line_box = None;
                cx.notify();
            }
        });
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        self.line_box = Some(LineBox {
            pane,
            field,
            _events: events,
        });
        cx.notify();
    }

    fn finish_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line_box) = self.line_box.take() else {
            return;
        };
        self.pane = line_box.pane;
        let typed = line_box.field.read(cx).text(cx);
        let mut numbers = typed
            .split([':', ','])
            .map(|number| number.trim().parse::<u32>().ok());
        if let (Some(Some(line)), Some(id)) = (numbers.next(), self.active().map(Tab::id)) {
            let column = numbers.next().flatten().unwrap_or(1);
            let at = Point::new(line.saturating_sub(1), column.saturating_sub(1));
            self.go_to(id, at, window, cx);
        } else {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    // The list of functions

    fn open_outline(&mut self, pane: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.panes.get(pane).map(|pane| pane.tab) else {
            return;
        };
        self.pane = pane;
        let Some((tab, editor)) = self.tab(id).zip(self.editor().cloned()) else {
            return;
        };
        let functions = tab.functions.clone();
        let row = cursor(&editor, cx).row;
        let list = cx.new(|cx| Outline::new(functions, row, window, cx));
        let events = cx.subscribe_in(&list, window, |this, list, event, window, cx| {
            let had_cursor = list.focus_handle(cx).is_focused(window);
            this.outline = None;
            match event {
                OutlineEvent::Chosen(at) => {
                    if let Some(id) = this.active().map(Tab::id) {
                        this.go_to(id, *at, window, cx);
                    }
                }
                OutlineEvent::Closed if had_cursor => this.focus_editor(window, cx),
                OutlineEvent::Closed => {}
            }
            cx.notify();
        });
        window.focus(&list.focus_handle(cx), cx);
        self.outline = Some(OpenOutline {
            pane,
            list,
            _events: events,
        });
        cx.notify();
    }

    // The palette and what only it has

    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        self.menu = None;
        let palette = cx.new(|cx| Palette::new(COMMANDS, self.sidebar.clone(), window, cx));
        cx.subscribe_in(&palette, window, |this, _, event, window, cx| {
            this.close_palette(window, cx);
            match event {
                PaletteEvent::Closed => {}
                PaletteEvent::Chosen(Choice::File(path)) => this.open(path.clone(), window, cx),
                PaletteEvent::Chosen(Choice::Command(command)) => {
                    if !this.tabs.is_empty() {
                        this.page = Page::Editor;
                    }
                    this.leave_settings();
                    this.focus_editor(window, cx);
                    (command.run)(this, window, cx);
                }
            }
        })
        .detach();
        window.focus(&palette.focus_handle(cx), cx);
        self.palette = Some(palette);
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.take() else {
            return;
        };
        // Unless something else took the cursor.
        if palette.focus_handle(cx).is_focused(window) {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    fn open_output(&mut self, cx: &mut Context<Self>) {
        if self.output_height <= CLOSED_OUTPUT + 20. {
            self.output_height = self.open_output;
            self.remember(cx);
            cx.notify();
        }
    }

    fn toggle_output(&mut self, page: output::Page, cx: &mut Context<Self>) {
        let open = self.output_height > CLOSED_OUTPUT + 20.;
        if open && self.output.read(cx).page() == page {
            self.open_output = self.output_height;
            self.output_height = CLOSED_OUTPUT;
            self.remember(cx);
            cx.notify();
        } else {
            self.output.update(cx, |output, cx| output.show(page, cx));
            self.open_output(cx);
        }
    }

    fn search(&mut self, how: &Deploy, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.panes.get(self.pane) {
            pane.search.update(cx, |search, cx| {
                search.deploy(how, None, window, cx);
            });
        }
    }

    /// Puts double quotes around what is selected, or an empty pair at the cursor.
    fn surround(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let snapshot = editor.display_snapshot(cx);
            let selections = editor.selections.all::<Point>(&snapshot);
            if selections.iter().all(|selection| selection.is_empty()) {
                editor.transact(window, cx, |editor, window, cx| {
                    editor.insert("\"\"", window, cx);
                    editor.move_left(&editing::MoveLeft, window, cx);
                });
                return;
            }
            let edits: Vec<_> = selections
                .iter()
                .filter(|selection| !selection.is_empty())
                .flat_map(|selection| [selection.start, selection.end])
                .map(|at| (at..at, "\""))
                .collect();
            let buffer = snapshot.buffer_snapshot();
            let inside: Vec<_> = selections
                .iter()
                .map(|selection| {
                    buffer.anchor_after(selection.start)..buffer.anchor_before(selection.end)
                })
                .collect();
            editor.transact(window, cx, |editor, window, cx| {
                editor.edit(edits, cx);
                editor.change_selections(Default::default(), window, cx, |selections| {
                    selections.select_anchor_ranges(inside)
                });
            });
        });
    }

    fn start_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_jump(cx);
        let Some(editor) = self.editor().cloned() else {
            return;
        };
        let targets = editor.update(cx, |editor, cx| {
            let targets = jump::targets(editor, window, cx);
            if !targets.is_empty() {
                jump::show(editor, &targets, cx);
            }
            targets
        });
        if targets.is_empty() {
            return;
        }
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            cx.stop_propagation();
            let key = event.keystroke.key.clone();
            this.update(cx, |this, cx| this.jump_key(&key, window, cx))
                .ok();
        });
        let moved = cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| {
            if matches!(
                event,
                EditorEvent::ScrollPositionChanged { .. }
                    | EditorEvent::SelectionsChanged { .. }
                    | EditorEvent::BufferEdited
                    | EditorEvent::Blurred
            ) {
                this.end_jump(cx);
            }
        });
        self.jump = Some(Jump {
            editor,
            targets,
            typed: String::new(),
            _events: [keys, moved],
        });
    }

    fn jump_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(jump) = &mut self.jump else { return };
        jump.typed.push_str(key);
        jump.targets
            .retain(|target| target.letters.starts_with(&jump.typed));
        match jump.targets.as_slice() {
            [target] if target.letters == jump.typed => {
                let (editor, at) = (jump.editor.clone(), target.at);
                self.end_jump(cx);
                editor.update(cx, |editor, cx| {
                    editor.change_selections(Default::default(), window, cx, |selections| {
                        selections.select_anchor_ranges([at..at])
                    })
                });
            }
            [] => self.end_jump(cx),
            left => jump
                .editor
                .update(cx, |editor, cx| jump::show(editor, left, cx)),
        }
    }

    fn end_jump(&mut self, cx: &mut Context<Self>) {
        if let Some(jump) = self.jump.take() {
            jump.editor.update(cx, jump::hide);
        }
    }

    // The action bar

    fn save_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active().map(Tab::id) {
            self.save(id, false, window, cx);
        }
    }

    fn save(&mut self, id: EntityId, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(id) else { return };
        let buffer = tab.buffer.clone();
        if tab.path(cx).is_none() {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.save_as(buffer, close, window, cx));
            return;
        }
        if !buffer.read(cx).has_conflict() {
            self.write(buffer, close, window, cx);
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("{} was changed by another program.", tab.name(cx)),
            Some("Saving would replace those changes with the text in this tab."),
            &["Save mine", "Load the file", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(0) => this.write(buffer, close, window, cx),
                Ok(1) => {
                    // Undo brings the unsaved text back.
                    let loaded = this.project.update(cx, |project, cx| {
                        project.reload_buffers([buffer].into_iter().collect(), true, cx)
                    });
                    loaded.detach_and_log_err(cx);
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn write(
        &mut self,
        buffer: Entity<Buffer>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = buffer.entity_id();
        let save = self
            .project
            .update(cx, |project, cx| project.save_buffer(buffer, cx));
        self.saving(id, save, close, window, cx);
    }

    fn save_as(
        &mut self,
        buffer: Entity<Buffer>,
        path: PathBuf,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = buffer.entity_id();
        let save = self.project.update(cx, |project, cx| {
            match project.project_path_for_absolute_path(&path, cx) {
                Some(at) => project.save_buffer_as(buffer, at, cx),
                None => Task::ready(Err(anyhow::anyhow!("it isn't in the open folder"))),
            }
        });
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.opened(&path, cx));
        self.saving(id, save, close, window, cx);
        self.focus_editor(window, cx);
    }

    fn saving(
        &mut self,
        id: EntityId,
        save: Task<anyhow::Result<()>>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let saved = save.await;
            this.update_in(cx, |this, window, cx| match saved {
                Ok(()) if close => this.remove_tab(id, window, cx),
                Ok(()) => cx.notify(),
                Err(error) => {
                    let name = this.tab(id).map(|tab| tab.name(cx)).unwrap_or_default();
                    this.say("error", &format!("Can't save {name}: {error:#}"), cx)
                }
            })
            .ok();
        })
        .detach();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active() {
            cx.write_to_clipboard(ClipboardItem::new_string(tab.buffer.read(cx).text()));
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.clear(window, cx));
        }
    }

    fn execute(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active().map(Tab::id) {
            self.execute_tab(id, cx);
        }
    }

    fn execute_tab(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(id) else { return };
        let buffer = tab.buffer.read(cx);
        // What's on disk, unless there are unsaved edits: another program may have just changed it.
        let on_disk = tab.path(cx).filter(|_| !buffer.is_dirty());
        let (name, text) = (tab.name(cx), buffer.text());
        self.send(name, on_disk, Some(text), cx);
    }

    /// A script from the list: its tab if it has one, as that may have unsaved edits.
    fn execute_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let tab = self
            .tabs
            .iter()
            .find(|tab| tab.path(cx).as_ref() == Some(&path));
        match tab.map(Tab::id) {
            Some(id) => self.execute_tab(id, cx),
            None => self.send(file_name(&path), Some(path), None, cx),
        }
    }

    /// Runs a file, or the text if there is no file or it can't be read.
    fn send(
        &mut self,
        name: SharedString,
        path: Option<PathBuf>,
        text: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (clients, missed) = self.accounts.read(cx).targets();
        if let Some(missed) = missed {
            self.say("warn", &missed, cx);
        }
        if clients.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let read = match path {
                Some(path) => Some(smol::fs::read_to_string(path).await),
                None => None,
            };
            this.update(cx, |this, cx| match (read, text) {
                (Some(Ok(source)), _) | (_, Some(source)) => {
                    this.link.execute(&clients, &name, &source)
                }
                (Some(Err(error)), None) => {
                    this.say("error", &format!("Can't read {name}: {error}"), cx)
                }
                (None, None) => {}
            })
            .ok();
        })
        .detach();
    }

    // Relapse

    fn on_relapse(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Clients(clients) => self
                .accounts
                .update(cx, |accounts, cx| accounts.set_clients(clients, cx)),
            Event::Sent {
                profile,
                result: Ok(()),
            } => self.say("info", &format!("Sent to {profile}"), cx),
            Event::Sent {
                profile,
                result: Err(error),
            } => self.say("error", &format!("[{profile}] {error}"), cx),
            Event::Output {
                profile,
                level,
                text,
            } => self.say(&level, &format!("[{profile}] {text}"), cx),
        }
    }

    fn say(&self, level: &str, text: &str, cx: &mut Context<Self>) {
        self.output
            .update(cx, |output, cx| output.push(level, text, cx));
    }

    // Drawing

    fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let window_button = |id: &'static str, icon_name: &str| {
            icon_button(id, icon_name, 34., 14., NORMAL)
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
            .border_color(color(TITLE_LINE))
            .on_mouse_down(MouseButton::Left, |event: &MouseDownEvent, window, _| {
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .child(icon("relapse", 22., STRONG).w(px(22.)).h(px(18.3)))
            .child(space(px(5.)))
            .child(label("RELAPSE", 15., STRONG).font_weight(gpui::FontWeight::BOLD))
            .child(space(px(12.)))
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
                            10.5,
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
                            .child(label("BETA", 9., QUIET).font_weight(gpui::FontWeight::BOLD)),
                    ),
            )
            .child(div().flex_1())
            .child(
                window_button("settings", "cog-outline")
                    .tooltip(Tooltip::text("Settings"))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_settings(window, cx))),
            )
            .child(space(px(5.)))
            .child(div().w(px(1.)).h_full().bg(color(LINE)))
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
            .child(
                window_button("close", "close")
                    .on_click(cx.listener(|this, _, window, cx| this.leave(window, cx))),
            )
    }

    fn page_button(
        &self,
        id: &'static str,
        icon_name: &str,
        name: &'static str,
        active: bool,
    ) -> gpui::Stateful<gpui::Div> {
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
            .child(icon(icon_name, 14., hex))
            .child(if active {
                semibold(name, 12.5, hex)
            } else {
                label(name, 12.5, hex)
            })
    }

    fn navigation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: Vec<_> = (0..self.tabs.len())
            .map(|index| self.tab_button(index, cx))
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
            .child(
                self.page_button("home", "home-outline", "Home", self.page == Page::Home)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.show_home(window, cx))),
            )
            .child(space(px(5.)))
            .child(
                self.page_button("editor", "code-tags", "Editor", self.page == Page::Editor)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.show_editor(window, cx))),
            )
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
                icon_button("new-tab", "plus", 24., 16., NORMAL)
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx))),
            )
    }

    fn tab_button(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[index];
        let id = tab.id();
        let name = tab.name(cx);
        let on_editor = self.page == Page::Editor;
        let active = on_editor && self.panes.get(self.pane).is_some_and(|pane| pane.tab == id);
        // In the other pane.
        let shown = on_editor && self.panes.iter().any(|pane| pane.tab == id);
        let dirty = tab.unsaved(cx);
        let gone = tab.file_gone(cx);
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
                        .bg(color(TAB_LINE)),
                )
            })
            .when(shown && !active, |tab| tab.bg(color(RAISED)))
            .when(!shown, |tab| tab.hover(|style| style.bg(color(HOVER))))
            .child(
                if active {
                    semibold(name.clone(), 11.5, STRONG)
                } else {
                    label(name.clone(), 11.5, NORMAL)
                }
                .when(gone, |name| name.line_through()),
            )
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
                        this.close(id, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.show(id, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close(id, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event, window, cx| this.tab_menu(id, event, window, cx)),
            )
            .on_drag(DraggedTab(id, name), |tab, _, _, cx| {
                cx.new(|_| TabGhost(tab.1.clone()))
            })
            .drag_over::<DraggedTab>(|style, _, _, _| style.bg(color(BAR_LINE)))
            .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| this.move_tab(tab.0, id, cx)))
            .into_any_element()
    }

    fn pane(
        &self,
        side: usize,
        tab: &Tab,
        editor: &Entity<Editor>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path = tab.path(cx);
        let mut parts: Vec<SharedString> = match &path {
            Some(path) => short_path(path)
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned().into())
                .collect(),
            None => vec![tab.name(cx)],
        };
        let file = parts.pop();
        let crumbs = parts.into_iter().flat_map(|part| {
            [
                label(part, 10.5, QUIET).into_any_element(),
                icon("chevron-right", 13., QUIET).into_any_element(),
            ]
        });
        let buffer = tab.buffer.read(cx);
        let language = match path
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
        let position = cursor(editor, cx);
        let function = outline::around(&tab.functions, position.row)
            .map(|index| tab.functions[index].name.clone());
        let has_functions = !tab.functions.is_empty();
        let position = format!("Ln {}, Col {}", position.row + 1, position.column + 1);
        let problems = problems::list(&tab.buffer, "".into(), cx);
        let errors = problems.iter().any(|problem| problem.error);
        let search = &self.panes[side].search;
        let frame = div().flex().flex_col().size_full().min_w_0();
        search::buffer_search::register_search_actions(frame, search.clone())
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
                    // Without room the folders go first.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink(1000.)
                            .min_w_0()
                            .gap(px(5.))
                            .overflow_hidden()
                            .children(crumbs),
                    )
                    .children(file.map(|file| label(file, 10.5, NORMAL).flex_none()))
                    .when(has_functions, |bar| {
                        bar.child(icon("chevron-right", 13., QUIET))
                            .child(self.outline_button(side, function, cx))
                    })
                    .child(div().flex_1())
                    .when(!problems.is_empty(), |bar| {
                        let hex = if errors { ACCENT } else { WARNING };
                        bar.child(
                            div()
                                .id(("problems", side))
                                .flex()
                                .flex_none()
                                .items_center()
                                .h(px(20.))
                                .mr(px(7.))
                                .px(px(5.))
                                .gap(px(4.))
                                .rounded(px(4.))
                                .cursor_pointer()
                                .hover(|style| style.bg(color(BAR_LINE)))
                                .child(icon("alert-outline", 14., hex))
                                .child(label(problems.len().to_string(), 10.5, hex))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.output.update(cx, |output, cx| {
                                        output.show(output::Page::Problems, cx)
                                    });
                                    this.open_output(cx);
                                })),
                        )
                    }),
            )
            .when(!search.read(cx).is_dismissed(), |pane| {
                pane.child(
                    div()
                        .flex_none()
                        .px(px(8.))
                        .py(px(5.))
                        .bg(color(PANEL))
                        .border_y_1()
                        .border_color(color(BAR_LINE))
                        .child(search.clone()),
                )
            })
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
                    .child(label(language, 10., QUIET))
                    .child(tick(11.))
                    .child(label(encoding, 10., QUIET))
                    .child(tick(11.))
                    .child(label(ending, 10., QUIET))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id(("position", side))
                            .relative()
                            .px(px(4.))
                            .mr(px(-4.))
                            .rounded(px(3.))
                            .cursor_pointer()
                            .hover(|style| style.bg(color(BAR_LINE)))
                            .child(label(position, 10., QUIET))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_line(side, window, cx)
                            }))
                            .children(
                                self.line_box
                                    .as_ref()
                                    .filter(|line_box| line_box.pane == side)
                                    .map(|line_box| self.line_popup(line_box, cx)),
                            ),
                    ),
            )
    }

    /// The function the cursor is in. A click lists them all.
    fn outline_button(
        &self,
        side: usize,
        function: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self
            .outline
            .as_ref()
            .filter(|outline| outline.pane == side)
            .map(|outline| outline.list.clone());
        let paint = if function.is_some() { NORMAL } else { QUIET };
        div()
            .id(("outline", side))
            .relative()
            .min_w(px(40.))
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(20.))
                    .px(px(5.))
                    .gap(px(4.))
                    .rounded(px(4.))
                    .hover(|style| style.bg(color(BAR_LINE)))
                    .when(open.is_some(), |button| button.bg(color(BAR_LINE)))
                    .child(icon("function-variant", 12., QUIET))
                    .child(
                        label(function.unwrap_or("Functions".into()), 10.5, paint)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(icon("chevron-down", 12., QUIET)),
            )
            // The press takes the cursor away from the list, which closes it before the click.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    this.outline_was_open = this
                        .outline
                        .as_ref()
                        .is_some_and(|outline| outline.pane == side);
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.outline_was_open {
                    this.open_outline(side, window, cx);
                }
            }))
            .children(open)
    }

    fn line_popup(&self, line_box: &LineBox, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        deferred(
            div()
                .key_context("LineBox")
                .occlude()
                .on_action(
                    cx.listener(|this, _: &::menu::Confirm, window, cx| {
                        this.finish_line(window, cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &::menu::Cancel, window, cx| {
                    this.line_box = None;
                    this.focus_editor(window, cx);
                    cx.notify();
                }))
                .absolute()
                .bottom(px(20.))
                .right_0()
                .w(px(170.))
                .px(px(9.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(OUTLINE))
                .bg(color(POPUP))
                .shadow_md()
                .child(line_box.field.clone()),
        )
    }

    fn panes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let split = self.panes.len() == 2;
        let mut row = div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<DraggedEdge>, _, cx| {
                    if event.drag(cx).0 == Edge::Split {
                        let x = event.event.position.x - event.bounds.left();
                        this.split_share = (x / event.bounds.size.width).clamp(0.2, 0.8);
                        this.remember(cx);
                        cx.notify();
                    }
                }),
            );
        for (side, pane) in self.panes.iter().enumerate() {
            let Some(tab) = self.tab(pane.tab) else {
                continue;
            };
            let Some(editor) = &tab.editors[side] else {
                continue;
            };
            if side == 1 {
                row = row.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(1.))
                        .h_full()
                        .bg(color(SPLIT_LINE))
                        .child(self.edge(Edge::Split)),
                );
            }
            let share = match (split, side) {
                (false, _) => 1.,
                (true, 0) => self.split_share,
                (true, _) => 1. - self.split_share,
            };
            let mut place = div()
                .h_full()
                .min_w_0()
                .flex_shrink(1.)
                .flex_basis(gpui::relative(share));
            if !split {
                place = place.flex_grow(1.);
            }
            row = row.child(place.child(self.pane(side, tab, editor, cx)));
        }
        row
    }

    /// The invisible strip that a line between two parts is dragged by.
    fn edge(&self, edge: Edge) -> impl IntoElement + use<> {
        let strip = div()
            .id(match edge {
                Edge::Sidebar => "edge-sidebar",
                Edge::Output => "edge-output",
                Edge::Split => "edge-split",
            })
            .absolute()
            .occlude()
            .on_drag(DraggedEdge(edge), |_, _, _, cx| cx.new(|_| Empty));
        deferred(match edge {
            Edge::Output => strip
                .top(px(-3.))
                .left_0()
                .w_full()
                .h(px(6.))
                .cursor(CursorStyle::ResizeUpDown),
            Edge::Sidebar => strip
                .top_0()
                .right(px(-3.))
                .h_full()
                .w(px(6.))
                .cursor(CursorStyle::ResizeLeftRight),
            Edge::Split => strip
                .top_0()
                .left(px(-3.))
                .h_full()
                .w(px(6.))
                .cursor(CursorStyle::ResizeLeftRight),
        })
    }

    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Settings {
            self.leave_settings();
        } else {
            self.page = Page::Settings;
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub fn open_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.accounts
            .update(cx, |accounts, cx| accounts.open(window, cx));
    }

    /// Where Execute sends the script. Opens the accounts.
    fn accounts_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accounts = self.accounts.read(cx);
        let open = accounts.is_open();
        let (name, dot, state) = accounts.shown();
        div()
            .id("accounts")
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .pl(px(10.))
            .pr(px(8.))
            .gap(px(6.))
            .rounded(px(5.))
            .border_1()
            .border_color(color(LINE))
            .bg(color(if open { HOVER } else { RAISED }))
            .cursor_pointer()
            .hover(|style| style.bg(color(HOVER)))
            .child(div().flex_none().size(px(5.)).rounded_full().bg(color(dot)))
            .child(semibold(name, 11., STRONG).max_w(px(180.)).truncate())
            .when(!state.is_empty(), |button| {
                button.child(label(state, 11., NORMAL))
            })
            .child(icon("chevron-down", 14., QUIET))
            .capture_any_mouse_down(
                cx.listener(move |this, _, _, _| this.accounts_were_open = open),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                // The press on the button already closed it.
                if !this.accounts_were_open {
                    this.open_accounts(window, cx);
                }
            }))
    }

    fn action_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .h(px(42.))
            .pr(px(12.))
            .border_t_1()
            .border_color(color(LINE))
            .child(
                flat("save", "content-save-outline", "Save")
                    .on_click(cx.listener(|this, _, window, cx| this.save_active(window, cx))),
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
            .child(div().w(px(1.)).h_full().bg(color(LINE)))
            .child(space(px(7.)))
            .child(self.accounts_button(cx))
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
                    .child(icon("play", 14., ACCENT))
                    .child(semibold("Execute", 11., ACCENT))
                    .on_click(cx.listener(|this, _, _, cx| this.execute(cx))),
            )
            // In the corner of the window: its button changes width with the name.
            .when(self.accounts.read(cx).is_open(), |bar| {
                bar.child(deferred(
                    div()
                        .absolute()
                        .bottom(px(38.))
                        .right(px(12.))
                        .child(self.accounts.clone()),
                ))
            })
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
            .bg(color(PANEL))
            .when(floating, |root| root.rounded(px(8.)))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save_active(window, cx)))
            .on_action(cx.listener(|this, _: &Execute, _, cx| this.execute(cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| this.ask_open(window, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| this.ask_folder(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(id) = this.active().map(Tab::id) {
                    this.close(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ReopenTab, window, cx| this.reopen(window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.step(this.tabs.len().saturating_sub(1), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindFile, window, cx| {
                this.sidebar
                    .update(cx, |sidebar, cx| sidebar.focus_search(window, cx))
            }))
            .on_action(
                cx.listener(|this, _: &GoToLine, window, cx| this.ask_line(this.pane, window, cx)),
            )
            .on_action(cx.listener(|this, _: &GoToFunction, window, cx| {
                this.open_outline(this.pane, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Settings, window, cx| this.toggle_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &::menu::Cancel, window, cx| {
                if this.page == Page::Settings {
                    this.toggle_settings(window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &OpenPalette, window, cx| this.toggle_palette(window, cx)),
            )
            .on_action(cx.listener(|this, _: &JumpHints, window, cx| this.start_jump(window, cx)))
            .on_action(cx.listener(|_, _: &Bigger, _, cx| zoom(1, cx)))
            .on_action(cx.listener(|_, _: &Smaller, _, cx| zoom(-1, cx)))
            .on_action(cx.listener(|_, _: &NormalSize, _, cx| zoom(0, cx)))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                for file in files.paths() {
                    this.open(file.clone(), window, cx);
                }
            }))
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
                    .on_drag_move(
                        cx.listener(|this, event: &DragMoveEvent<DraggedEdge>, _, cx| {
                            let at = event.event.position;
                            match event.drag(cx).0 {
                                Edge::Sidebar => {
                                    let width: f32 = (at.x - event.bounds.left()).into();
                                    this.sidebar_width = width.clamp(180., 480.);
                                }
                                Edge::Output => {
                                    let height: f32 = (event.bounds.bottom() - at.y).into();
                                    let whole: f32 = event.bounds.size.height.into();
                                    this.output_height = height.clamp(CLOSED_OUTPUT, whole - 150.);
                                }
                                Edge::Split => return,
                            }
                            this.remember(cx);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(self.sidebar_width))
                            .h_full()
                            .child(
                                self.sidebar
                                    .clone()
                                    .cached(StyleRefinement::default().absolute().size_full()),
                            )
                            .child(self.edge(Edge::Sidebar)),
                    )
                    .when(self.page == Page::Settings, |body| {
                        body.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(self.settings.clone()),
                        )
                    })
                    .when(self.page != Page::Settings, |body| {
                        body.child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(if self.page == Page::Home {
                                    let recents = self.sidebar.read(cx).last_files(8);
                                    home(recents, cx).into_any_element()
                                } else {
                                    self.panes(cx).into_any_element()
                                })
                                .child(
                                    div()
                                        .relative()
                                        .flex_none()
                                        .h(px(self.output_height))
                                        .border_t_1()
                                        .border_color(color(OUTPUT_LINE))
                                        .child(self.output.clone().cached(
                                            StyleRefinement::default().absolute().size_full(),
                                        ))
                                        .child(self.edge(Edge::Output)),
                                ),
                        )
                    }),
            )
            .child(self.action_bar(cx))
            .children(self.menu.as_ref().map(Menu::element))
            .children(self.palette.clone())
    }
}
