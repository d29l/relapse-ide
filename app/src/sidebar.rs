// SPDX-License-Identifier: GPL-3.0-or-later
//! File search, recents and the open folder. Redraws apart from the code.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

use collections::HashSet;
use editor::{Editor, EditorEvent};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, Focusable as _, FontWeight,
    ListAlignment, ListState, MouseButton, MouseDownEvent, Pixels, Point, PromptLevel,
    SharedString, Subscription, Window, canvas, div, list, point, prelude::*, px,
};
use language::Buffer;
use path::rel_path::RelPath;
use project::{Project, ProjectPath, Worktree};
use ui::{IconPosition, Tooltip};
use worktree::{EntryKind, Snapshot};

use crate::{
    look::*,
    menu::{HasMenu, Menu},
    state::State,
};

const MOST_RECENTS: usize = 7;
const MOST_RESULTS: usize = 200;
const MOST_FOLDERS: usize = 6;

pub enum SidebarEvent {
    Open(PathBuf),
    OpenAside(PathBuf),
    Execute(PathBuf),
    /// A name was picked for a tab that has no file. The file exists now, and is empty.
    SaveAs {
        buffer: Entity<Buffer>,
        path: PathBuf,
        close: bool,
    },
    Say(String),
    /// "Open folder..." was chosen.
    AskFolder,
    /// Done here: the cursor goes back to the code.
    Leave,
    /// Something to remember for the next start changed.
    Changed,
}

/// What the name being typed is for.
enum Purpose {
    File(PathBuf),
    Folder(PathBuf),
    Rename(PathBuf),
    SaveAs { buffer: Entity<Buffer>, close: bool },
}

struct Naming {
    purpose: Purpose,
    field: Entity<Editor>,
    error: Option<SharedString>,
    _events: Subscription,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Folder {
        open: bool,
    },
    File,
    /// The name being typed, for a file or a folder.
    Naming {
        folder: bool,
    },
}

struct Row {
    path: PathBuf,
    name: SharedString,
    /// Shown behind a search result.
    place: SharedString,
    depth: usize,
    kind: Kind,
}

pub struct Sidebar {
    project: Entity<Project>,
    scripts: PathBuf,
    /// Shown instead of the scripts.
    chosen: Option<PathBuf>,
    /// The last ones that were chosen.
    last_folders: Vec<PathBuf>,
    /// What is shown, once it could be read.
    folder: Option<Entity<Worktree>>,
    open_folders: HashSet<PathBuf>,
    rows: Vec<Row>,
    list: ListState,
    recents: Vec<PathBuf>,
    favourites: Vec<PathBuf>,
    search: Entity<Editor>,
    searching: bool,
    /// The marked search result.
    picked: usize,
    naming: Option<Naming>,
    menu: Option<Menu>,
    /// Where the list of folders opens, and whether it was open when its button was pressed.
    folders_at: Rc<Cell<Point<Pixels>>>,
    folders_were_open: bool,
    _events: Vec<Subscription>,
}

impl EventEmitter<SidebarEvent> for Sidebar {}

impl HasMenu for Sidebar {
    fn menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
}

pub fn file_name(path: &Path) -> SharedString {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
        .into()
}

/// Short enough for a menu: the end of a path says the most.
fn menu_path(path: &Path) -> String {
    const MOST: usize = 44;
    let path = short_path(path).to_string_lossy().into_owned();
    let count = path.chars().count();
    if count <= MOST {
        return path;
    }
    let end: String = path.chars().skip(count - MOST).collect();
    match end.find('/') {
        Some(cut) => format!("\u{2026}{}", &end[cut..]),
        None => format!("\u{2026}{end}"),
    }
}

fn is_script(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == "lua" || ext == "luau")
}

fn hidden(path: &RelPath) -> bool {
    path.components().any(|part| part.starts_with('.'))
}

impl Sidebar {
    pub fn new(
        project: Entity<Project>,
        scripts: PathBuf,
        state: &State,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = text_field("Search files...", 11., window, cx);
        let events = vec![
            cx.subscribe(&project, |this, _, event, cx| {
                if matches!(event, project::Event::WorktreeUpdatedEntries(id, _)
                    if this.folder.as_ref().is_some_and(|folder| folder.read(cx).id() == *id))
                {
                    this.rebuild(cx);
                }
            }),
            cx.subscribe(&search, |this, search, event: &EditorEvent, cx| {
                if matches!(event, EditorEvent::BufferEdited) {
                    this.searching = !search.read(cx).text(cx).trim().is_empty();
                    this.picked = 0;
                    this.rebuild(cx);
                }
            }),
        ];
        let mut this = Self {
            project,
            scripts,
            chosen: state.folder.clone(),
            last_folders: state.last_folders.clone(),
            folder: None,
            open_folders: state.open_folders.iter().cloned().collect(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            recents: state.recents.clone(),
            favourites: state.favourites.clone(),
            search,
            searching: false,
            picked: 0,
            naming: None,
            menu: None,
            folders_at: Rc::default(),
            folders_were_open: false,
            _events: events,
        };
        this.show_folder(cx);
        this
    }

    /// The scripts folder is another one now.
    pub fn set_scripts(&mut self, scripts: PathBuf, cx: &mut Context<Self>) {
        self.scripts = scripts;
        self.open_folder(None, cx);
    }

    /// None is the scripts folder.
    pub fn open_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.chosen = folder.filter(|folder| *folder != self.scripts);
        if let Some(folder) = &self.chosen {
            self.last_folders.retain(|known| known != folder);
            self.last_folders.insert(0, folder.clone());
            self.last_folders.truncate(MOST_FOLDERS);
        }
        self.naming = None;
        self.show_folder(cx);
        cx.emit(SidebarEvent::Changed);
    }

    fn show_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = self.chosen.clone();
        let path = chosen.clone().unwrap_or_else(|| self.scripts.clone());
        let ready = match &chosen {
            Some(folder) => std::fs::read_dir(folder).map(drop),
            None => std::fs::create_dir_all(&path),
        };
        // Its own, also inside another one: that may have left out parts of it.
        let known = self
            .project
            .read(cx)
            .visible_worktrees(cx)
            .find(|folder| *folder.read(cx).abs_path() == *path);
        let folder = match (&ready, known) {
            (Err(_), _) => None,
            (_, Some(known)) => Some(gpui::Task::ready(Ok(known))),
            _ => Some(self.project.update(cx, |project, cx| {
                project
                    .worktree_store()
                    .update(cx, |folders, cx| folders.create_worktree(&path, true, cx))
            })),
        };
        cx.spawn(async move |this, cx| {
            let folder = match (ready, folder) {
                (Ok(()), Some(folder)) => folder.await,
                (Err(error), _) => Err(error.into()),
                _ => return,
            };
            this.update(cx, |this, cx| {
                // Another one was chosen meanwhile.
                if this.chosen != chosen {
                    return;
                }
                match folder {
                    Ok(folder) => {
                        this.folder = Some(folder);
                        this.leave_folders(cx);
                        this.rebuild(cx);
                        this.list.scroll_to_reveal_item(0);
                    }
                    Err(error) => {
                        cx.emit(SidebarEvent::Say(format!(
                            "Can't open the folder {}: {error:#}",
                            path.display()
                        )));
                        if let Some(folder) = chosen {
                            this.last_folders.retain(|known| *known != folder);
                            this.open_folder(None, cx);
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Stops watching the folders that were shown before, unless a tab still has a file from there.
    fn leave_folders(&self, cx: &mut Context<Self>) {
        let shown = self.folder.as_ref().map(|folder| folder.read(cx).id());
        self.project.update(cx, |project, cx| {
            let used: HashSet<_> = project
                .opened_buffers(cx)
                .iter()
                .filter_map(|buffer| Some(buffer.read(cx).file()?.worktree_id(cx)))
                .collect();
            let folders: Vec<_> = project
                .visible_worktrees(cx)
                .map(|folder| folder.read(cx).id())
                .filter(|id| Some(*id) != shown && !used.contains(id))
                .collect();
            for id in folders {
                project.remove_worktree(id, cx);
            }
        });
    }

    /// Where a file is in the shown folder.
    fn place(&self, path: &Path, cx: &App) -> Option<ProjectPath> {
        let folder = self.folder.as_ref()?.read(cx);
        let inside = path.strip_prefix(folder.abs_path()).ok()?;
        Some(ProjectPath {
            worktree_id: folder.id(),
            path: RelPath::new(inside, folder.path_style()).ok()?.into_arc(),
        })
    }

    fn folders_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let open = |folder: Option<PathBuf>| {
            window.handler_for(&this, move |this: &mut Self, _, cx| {
                this.open_folder(folder.clone(), cx)
            })
        };
        let scripts = open(None);
        let others: Vec<_> = self
            .last_folders
            .iter()
            .filter(|folder| **folder != self.scripts)
            .map(|folder| {
                let shown = self.chosen.as_ref() == Some(folder);
                (menu_path(folder), shown, open(Some(folder.clone())))
            })
            .collect();
        let ask = window.handler_for(&this, |_: &mut Self, _, cx| {
            cx.emit(SidebarEvent::AskFolder)
        });
        let at_scripts = self.chosen.is_none();
        let start = IconPosition::Start;
        self.open_menu(self.folders_at.get(), window, cx, move |menu| {
            let menu = menu.toggleable_entry("Scripts folder", at_scripts, start, None, scripts);
            others
                .into_iter()
                .fold(menu, |menu, (name, shown, open)| {
                    menu.toggleable_entry(name, shown, start, None, open)
                })
                .separator()
                // Not a choice, but in line with them.
                .toggleable_entry("Open folder...", false, start, None, ask)
        });
    }

    pub fn remember(&self, state: &mut State) {
        state.recents = self.recents.clone();
        state.favourites = self.favourites.clone();
        state.open_folders = self.open_folders.iter().cloned().collect();
        state.folder = self.chosen.clone();
        state.last_folders = self.last_folders.clone();
    }

    pub fn opened(&mut self, path: &Path, cx: &mut Context<Self>) {
        // A favourite keeps its place.
        if !self.favourites.iter().any(|known| known == path) {
            self.recents.retain(|recent| recent != path);
            self.recents.insert(0, path.to_path_buf());
            self.recents.truncate(MOST_RECENTS);
        }
        cx.emit(SidebarEvent::Changed);
        cx.notify();
    }

    pub fn forget(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.recents.retain(|recent| !recent.starts_with(path));
        self.favourites.retain(|known| !known.starts_with(path));
        cx.emit(SidebarEvent::Changed);
        cx.notify();
    }

    fn toggle_favourite(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.favourites.iter().any(|known| known == path) {
            self.favourites.retain(|known| known != path);
            self.recents.insert(0, path.to_path_buf());
            self.recents.truncate(MOST_RECENTS);
        } else {
            self.recents.retain(|recent| recent != path);
            self.favourites.push(path.to_path_buf());
        }
        cx.emit(SidebarEvent::Changed);
        cx.notify();
    }

    fn root(&self, cx: &Context<Self>) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.read(cx).abs_path().to_path_buf())
    }

    // The list

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        let snapshot = folder.read(cx).snapshot();
        let mut rows = Vec::new();
        if self.searching {
            self.find(&snapshot, &self.search.read(cx).text(cx), &mut rows);
            self.picked = self.picked.min(rows.len().saturating_sub(1));
        } else {
            self.add_folder(&snapshot, RelPath::empty(), 0, &mut rows);
        }
        // Keeps its place: only the changed part is measured again.
        let same = |old: &Row, new: &Row| {
            old.path == new.path && old.kind == new.kind && old.depth == new.depth
        };
        let start = std::iter::zip(&self.rows, &rows)
            .take_while(|(old, new)| same(old, new))
            .count();
        let end = std::iter::zip(self.rows[start..].iter().rev(), rows[start..].iter().rev())
            .take_while(|(old, new)| same(old, new))
            .count();
        self.list
            .splice(start..self.rows.len() - end, rows.len() - start - end);
        self.rows = rows;
        cx.notify();
    }

    fn naming_row(&self, folder: &Path) -> Option<bool> {
        match &self.naming.as_ref()?.purpose {
            Purpose::File(parent) if parent == folder => Some(false),
            Purpose::Folder(parent) if parent == folder => Some(true),
            _ => None,
        }
    }

    fn add_folder(&self, snapshot: &Snapshot, parent: &RelPath, depth: usize, rows: &mut Vec<Row>) {
        let here = snapshot.absolutize(parent);
        let save_as = depth == 0
            && matches!(&self.naming, Some(naming) if matches!(naming.purpose, Purpose::SaveAs { .. }));
        if let Some(folder) = self.naming_row(&here).or(save_as.then_some(false)) {
            rows.push(Row {
                path: PathBuf::new(),
                name: "".into(),
                place: "".into(),
                depth,
                kind: Kind::Naming { folder },
            });
        }
        let mut found: Vec<_> = snapshot
            .child_entries(parent)
            .filter_map(|entry| Some((entry, entry.path.file_name()?)))
            .filter(|(_, name)| !name.starts_with('.'))
            .collect();
        found.sort_by_key(|(entry, name)| (!entry.is_dir(), name.to_lowercase()));
        for (entry, name) in found {
            let path = snapshot.absolutize(&entry.path);
            let renaming = matches!(&self.naming, Some(Naming { purpose: Purpose::Rename(old), .. }) if *old == path);
            let open = entry.is_dir() && self.open_folders.contains(&path);
            rows.push(Row {
                name: name.to_string().into(),
                place: "".into(),
                depth,
                kind: if renaming {
                    Kind::Naming {
                        folder: entry.is_dir(),
                    }
                } else if entry.is_dir() {
                    Kind::Folder { open }
                } else {
                    Kind::File
                },
                path,
            });
            if open {
                self.add_folder(snapshot, &entry.path, depth + 1, rows);
            }
        }
    }

    /// Files whose path has every word that was typed, best name matches first.
    fn find(&self, snapshot: &Snapshot, query: &str, rows: &mut Vec<Row>) {
        let query = query.trim().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found = Vec::new();
        for entry in snapshot.files(true, 0) {
            if hidden(&entry.path) {
                continue;
            }
            let Some(name) = entry.path.file_name() else {
                continue;
            };
            let whole = entry.path.as_unix_str().to_lowercase();
            if !words.iter().all(|word| whole.contains(word)) {
                continue;
            }
            let lower = name.to_lowercase();
            let rank = if lower.starts_with(&query) {
                0
            } else if words.iter().all(|word| lower.contains(word)) {
                1
            } else {
                2
            };
            found.push((rank, lower, entry));
        }
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        rows.extend(found.into_iter().take(MOST_RESULTS).map(|(_, _, entry)| {
            Row {
                path: snapshot.absolutize(&entry.path),
                name: entry
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string()
                    .into(),
                place: entry
                    .path
                    .parent()
                    .map(|parent| parent.as_unix_str().to_string())
                    .unwrap_or_default()
                    .into(),
                depth: 0,
                kind: Kind::File,
            }
        }));
    }

    /// For the palette. Without a name: the recent ones first.
    /// Favourites first.
    pub fn last_files(&self, most: usize) -> Vec<PathBuf> {
        let files = self.favourites.iter().chain(&self.recents);
        files.take(most).cloned().collect()
    }

    pub fn quick_files(&self, name: &str, cx: &App) -> Vec<(PathBuf, SharedString)> {
        let mut rows = Vec::new();
        if let Some(folder) = &self.folder {
            self.find(&folder.read(cx).snapshot(), name, &mut rows);
        }
        let found = rows.into_iter().map(|row| row.path);
        let name = name.to_lowercase();
        let recents = self.recents.iter().filter(|path| {
            let path = path.to_string_lossy().to_lowercase();
            name.split_whitespace().all(|word| path.contains(word))
        });
        let files: Vec<PathBuf> = if name.trim().is_empty() {
            recents.cloned().chain(found).collect()
        } else {
            found.chain(recents.cloned()).collect()
        };
        let mut seen = HashSet::default();
        files
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .map(|path| (path.clone(), file_name(&path)))
            .collect()
    }

    fn toggle(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.open_folders.remove(&path) {
            self.load_folder(&path, cx);
            self.open_folders.insert(path);
        }
        cx.emit(SidebarEvent::Changed);
        self.rebuild(cx);
    }

    /// Folders that a .gitignore names are only read once they are opened.
    fn load_folder(&self, path: &Path, cx: &mut Context<Self>) {
        let Some(at) = self.place(path, cx) else {
            return;
        };
        self.project.update(cx, |project, cx| {
            let Some(entry) = project.entry_for_path(&at, cx) else {
                return;
            };
            if entry.kind == EntryKind::UnloadedDir
                && let Some(load) = project.expand_entry(at.worktree_id, entry.id, cx)
            {
                load.detach_and_log_err(cx);
            }
        });
    }

    // Search

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.search.focus_handle(cx);
        window.focus(&focus, cx);
        self.search.update(cx, |search, cx| {
            search.select_all(&Default::default(), window, cx)
        });
    }

    fn pick(&mut self, down: bool, cx: &mut Context<Self>) {
        if !self.searching || self.rows.is_empty() {
            return;
        }
        let count = self.rows.len();
        self.picked = (self.picked + if down { 1 } else { count - 1 }) % count;
        self.list.scroll_to_reveal_item(self.picked);
        cx.notify();
    }

    fn open_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.searching {
            return;
        }
        if let Some(row) = self.rows.get(self.picked) {
            cx.emit(SidebarEvent::Open(row.path.clone()));
            self.end_search(window, cx);
        }
    }

    fn end_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.clear(window, cx));
    }

    // Names

    /// Asks for a name for a tab that has no file yet.
    pub fn save_as(
        &mut self,
        buffer: Entity<Buffer>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_name(Purpose::SaveAs { buffer, close }, window, cx);
    }

    fn ask_name(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        self.end_search(window, cx);
        self.searching = false;
        let hint = match &purpose {
            Purpose::Folder(_) => "Folder name",
            Purpose::Rename(_) => "New name",
            Purpose::File(_) => "File name",
            Purpose::SaveAs { .. } => "Save as...",
        };
        let field = text_field(hint, 11., window, cx);
        if let Purpose::Rename(path) = &purpose {
            let name = file_name(path);
            // Selects the part before the ending.
            let stem = match name.rfind('.') {
                Some(dot) if dot > 0 && path.is_file() => dot,
                _ => name.len(),
            };
            field.update(cx, |field, cx| {
                field.set_text(name.to_string(), window, cx);
                field.change_selections(Default::default(), window, cx, |selections| {
                    selections
                        .select_ranges([multi_buffer::MultiBufferOffset(0)
                            ..multi_buffer::MultiBufferOffset(stem)])
                });
            });
        }
        if let Purpose::File(folder) | Purpose::Folder(folder) = &purpose
            && self.root(cx).as_ref() != Some(folder)
        {
            self.load_folder(folder, cx);
            self.open_folders.insert(folder.clone());
        }
        let events =
            cx.subscribe_in(
                &field,
                window,
                |this, _, event: &EditorEvent, _, cx| match event {
                    EditorEvent::Blurred => {
                        this.naming = None;
                        this.rebuild(cx);
                    }
                    EditorEvent::BufferEdited => {
                        if let Some(naming) = &mut this.naming
                            && naming.error.take().is_some()
                        {
                            cx.notify();
                        }
                    }
                    _ => {}
                },
            );
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        self.naming = Some(Naming {
            purpose,
            field,
            error: None,
            _events: events,
        });
        self.rebuild(cx);
        if let Some(row) = self
            .rows
            .iter()
            .position(|row| matches!(row.kind, Kind::Naming { .. }))
        {
            self.list.scroll_to_reveal_item(row);
        }
    }

    fn finish_name(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root(cx) else { return };
        let Some(naming) = &mut self.naming else {
            return;
        };
        let typed = naming.field.read(cx).text(cx).trim().to_string();
        if typed.is_empty() {
            self.cancel_name(cx);
            return;
        }
        if typed.contains('/') || typed.starts_with('.') {
            naming.error = Some("Names can't have a / or start with a dot.".into());
            cx.notify();
            return;
        }
        let script = || {
            if Path::new(&typed).extension().is_some() {
                typed.clone()
            } else {
                format!("{typed}.luau")
            }
        };
        // `create_new`: a name that is taken is an error, never an overwrite.
        let new_file = |path: PathBuf| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map(|_| path)
        };
        let done = match &naming.purpose {
            Purpose::File(folder) => new_file(folder.join(script())).map(|path| {
                cx.emit(SidebarEvent::Open(path));
            }),
            Purpose::Folder(folder) => {
                let path = folder.join(&typed);
                std::fs::create_dir(&path).map(|()| {
                    self.open_folders.insert(path);
                    cx.emit(SidebarEvent::Changed);
                })
            }
            Purpose::SaveAs { buffer, close } => {
                let (buffer, close) = (buffer.clone(), *close);
                new_file(root.join(script())).map(|path| {
                    cx.emit(SidebarEvent::SaveAs {
                        buffer,
                        path,
                        close,
                    });
                })
            }
            Purpose::Rename(old) => {
                let old = old.clone();
                let new = old.with_file_name(&typed);
                if old == new {
                    Ok(())
                } else if new.symlink_metadata().is_ok() {
                    Err(std::io::ErrorKind::AlreadyExists.into())
                } else {
                    self.rename(old, new, cx);
                    Ok(())
                }
            }
        };
        match done {
            Ok(()) => {
                self.naming = None;
                self.rebuild(cx);
                cx.emit(SidebarEvent::Leave);
            }
            Err(error) => {
                if let Some(naming) = &mut self.naming {
                    naming.error = Some(match error.kind() {
                        std::io::ErrorKind::AlreadyExists => "That name is taken.".into(),
                        _ => error.to_string().into(),
                    });
                }
                cx.notify();
            }
        }
    }

    fn cancel_name(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        cx.emit(SidebarEvent::Leave);
        self.rebuild(cx);
    }

    /// Through the project, so open tabs follow the file.
    fn rename(&mut self, old: PathBuf, new: PathBuf, cx: &mut Context<Self>) {
        let places = self.place(&old, cx).zip(self.place(&new, cx));
        let renamed = self.project.update(cx, |project, cx| {
            let (from, to) = places?;
            let entry = project.entry_for_path(&from, cx)?.id;
            Some(project.rename_entry(entry, to, cx))
        });
        let Some(renamed) = renamed else { return };
        cx.spawn(async move |this, cx| {
            let renamed = renamed.await;
            this.update(cx, |this, cx| {
                if let Err(error) = renamed {
                    cx.emit(SidebarEvent::Say(format!(
                        "Can't rename {}: {error:#}",
                        old.display()
                    )));
                    return;
                }
                let moved = |path: &PathBuf| match path.strip_prefix(&old) {
                    Ok(rest) if rest.as_os_str().is_empty() => new.clone(),
                    Ok(rest) => new.join(rest),
                    Err(_) => path.clone(),
                };
                this.recents = this.recents.iter().map(moved).collect();
                this.favourites = this.favourites.iter().map(moved).collect();
                this.open_folders = this.open_folders.iter().map(moved).collect();
                cx.emit(SidebarEvent::Changed);
                this.rebuild(cx);
            })
        })
        .detach_and_log_err(cx);
    }

    fn trash(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Move {} to the trash?", file_name(&path)),
            None,
            &["Move to trash", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return anyhow::Ok(());
            }
            let trashed = this.update(cx, |this, cx| {
                let at = this.place(&path, cx)?;
                this.project.update(cx, |project, cx| {
                    let entry = project.entry_for_path(&at, cx)?.id;
                    project.trash_entry(entry, cx)
                })
            })?;
            let Some(trashed) = trashed else {
                return Ok(());
            };
            let trashed = trashed.await;
            this.update(cx, |this, cx| match trashed {
                Ok(_) => this.forget(&path, cx),
                Err(error) => cx.emit(SidebarEvent::Say(format!(
                    "Can't move {} to the trash: {error:#}",
                    path.display()
                ))),
            })
        })
        .detach_and_log_err(cx);
    }

    // Right-click

    fn row_menu(
        &mut self,
        path: PathBuf,
        folder: bool,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        type Run = fn(&mut Sidebar, &Path, &mut Window, &mut Context<Sidebar>);
        let act = |run: Run| {
            let (this, path) = (this.downgrade(), path.clone());
            move |window: &mut Window, cx: &mut gpui::App| {
                this.update(cx, |this, cx| run(this, &path, window, cx))
                    .ok();
            }
        };
        let open_aside = act(|_, path, _, cx| cx.emit(SidebarEvent::OpenAside(path.to_path_buf())));
        let execute = act(|_, path, _, cx| cx.emit(SidebarEvent::Execute(path.to_path_buf())));
        let favourite = act(|this, path, _, cx| this.toggle_favourite(path, cx));
        let new_file = act(|this, path, window, cx| {
            this.ask_name(Purpose::File(path.to_path_buf()), window, cx)
        });
        let new_folder = act(|this, path, window, cx| {
            this.ask_name(Purpose::Folder(path.to_path_buf()), window, cx)
        });
        let rename = act(|this, path, window, cx| {
            this.ask_name(Purpose::Rename(path.to_path_buf()), window, cx)
        });
        let forget = act(|this, path, _, cx| this.forget(path, cx));
        let copy = act(|_, path, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(path.to_string_lossy().into()))
        });
        let reveal = act(|_, path, _, cx| cx.reveal_path(path));
        let trash = act(|this, path, window, cx| this.trash(path.to_path_buf(), window, cx));
        let script = !folder && is_script(&path);
        let known = self.favourites.contains(&path);
        let recent = self.recents.contains(&path);
        let ours = self.root(cx).is_some_and(|root| path.starts_with(root));
        self.open_menu(at, window, cx, move |menu| {
            let menu = if folder {
                menu.entry("New file here", None, new_file).entry(
                    "New folder here",
                    None,
                    new_folder,
                )
            } else {
                menu.when(script, |menu| {
                    menu.entry("Execute", None, execute).separator()
                })
                .entry("Open to the side", None, open_aside)
                .entry(
                    if known {
                        "Remove from favourites"
                    } else {
                        "Add to favourites"
                    },
                    None,
                    favourite,
                )
            };
            menu.when(recent, |menu| {
                menu.entry("Remove from recents", None, forget)
            })
            .separator()
            .entry("Copy path", None, copy)
            .entry("Show in file manager", None, reveal)
            // Only files in the list below can be changed from here.
            .when(ours, |menu| {
                menu.separator()
                    .entry("Rename", None, rename)
                    .entry("Move to trash", None, trash)
            })
        });
    }

    // Drawing

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let path = row.path.clone();
        let kind = row.kind;
        if let Kind::Naming { folder } = kind {
            return self.name_box(row.depth, folder, cx).into_any_element();
        }
        let folder = matches!(kind, Kind::Folder { .. });
        let (icon_name, hex) = match kind {
            Kind::Folder { open: true } => ("chevron-down", QUIET),
            Kind::Folder { open: false } => ("chevron-right", QUIET),
            _ if is_script(&path) => ("code-tags", ACCENT),
            _ => ("file-document-outline", QUIET),
        };
        let picked = self.searching && index == self.picked;
        div()
            .w_full()
            .px(px(6.))
            .child(
                div()
                    .id(index)
                    .flex()
                    .items_center()
                    .h(px(if folder { 30. } else { 28. }))
                    .pl(px(8. + 14. * row.depth as f32))
                    .pr(px(6.))
                    .gap(px(7.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(picked, |row| row.bg(color(HOVER)))
                    .hover(|style| style.bg(color(if picked { HOVER } else { ROW_HOVER })))
                    .child(icon(icon_name, 14., hex))
                    .child(
                        label(row.name.clone(), 11., NORMAL)
                            .truncate()
                            .when(folder, |name| name.font_weight(FontWeight::SEMIBOLD)),
                    )
                    .when(!row.place.is_empty(), |line| {
                        line.child(
                            label(row.place.clone(), 9.5, QUIET)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                    })
                    .on_click(cx.listener({
                        let path = path.clone();
                        move |this, _, window, cx| {
                            if folder {
                                this.toggle(path.clone(), cx);
                            } else {
                                cx.emit(SidebarEvent::Open(path.clone()));
                                if this.searching {
                                    this.end_search(window, cx);
                                }
                            }
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.row_menu(path.clone(), folder, event.position, window, cx)
                        }),
                    ),
            )
            .into_any_element()
    }

    fn name_box(
        &self,
        depth: usize,
        folder: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let naming = self.naming.as_ref();
        let error = naming.and_then(|naming| naming.error.clone());
        div()
            .w_full()
            .px(px(6.))
            .py(px(1.))
            .child(
                div()
                    .key_context("NameBox")
                    .on_action(cx.listener(|this, _: &::menu::Confirm, _, cx| this.finish_name(cx)))
                    .on_action(cx.listener(|this, _: &::menu::Cancel, _, cx| this.cancel_name(cx)))
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .pl(px(7. + 14. * depth as f32))
                    .pr(px(6.))
                    .gap(px(7.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(color(if error.is_some() { ACCENT } else { ACCENT_LINE }))
                    .bg(color(PANEL))
                    .child(icon(
                        if folder {
                            "folder-outline"
                        } else {
                            "code-tags"
                        },
                        11.,
                        QUIET,
                    ))
                    .children(
                        naming.map(|naming| div().flex_1().min_w_0().child(naming.field.clone())),
                    ),
            )
            .children(error.map(|error| {
                label(error, 10., ACCENT)
                    .whitespace_normal()
                    .px(px(8.))
                    .py(px(3.))
            }))
    }

    fn recent(
        &self,
        path: &Path,
        favourite: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = SharedString::from(format!("recent-{}", path.display()));
        let opens = path.to_path_buf();
        let stars = path.to_path_buf();
        let menus = path.to_path_buf();
        let shown = short_path(path);
        div()
            .id(id.clone())
            .group(id.clone())
            .flex()
            .flex_none()
            .items_center()
            .h(px(46.))
            .pb(px(3.))
            .pl(px(9.))
            .pr(px(14.))
            .gap(px(2.))
            .cursor_pointer()
            .hover(|style| style.bg(color(ROW_HOVER)))
            .child(
                // The icon is the favourite button: it turns into a star under the mouse.
                div()
                    .id("star")
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(4.))
                    .hover(|style| style.bg(color(BAR_LINE)))
                    .tooltip(Tooltip::text(if favourite {
                        "Remove from favourites"
                    } else {
                        "Add to favourites"
                    }))
                    .when(favourite, |star| star.child(icon("star", 13., ACCENT)))
                    .when(!favourite, |star| {
                        star.child(
                            div()
                                .absolute()
                                .group_hover(id.clone(), |style| style.invisible())
                                .child(icon("code-tags", 14., QUIET)),
                        )
                        .child(
                            div()
                                .absolute()
                                .invisible()
                                .group_hover(id, |style| style.visible())
                                .child(icon("star", 13., HANDLE)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_favourite(&stars, cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(semibold(file_name(path), 11., NORMAL).truncate())
                    .child(label(shown.to_string_lossy().into_owned(), 9.5, QUIET).truncate()),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SidebarEvent::Open(opens.clone()))))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.row_menu(menus.clone(), false, event.position, window, cx)
                }),
            )
    }

    fn tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        list(
            self.list.clone(),
            cx.processor(|this, index: usize, _, cx| this.row(index, cx)),
        )
        .flex_1()
        .min_h_0()
    }

    fn new_button(
        &self,
        id: &'static str,
        text: &'static str,
        purpose: fn(PathBuf) -> Purpose,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .h(px(26.))
            .rounded(px(4.))
            .border_1()
            .border_color(color(OUTLINE))
            .bg(color(RAISED))
            .cursor_pointer()
            .hover(|style| style.bg(color(HOVER)))
            .child(semibold(text, 11., NORMAL))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(root) = this.root(cx) {
                    this.ask_name(purpose(root), window, cx);
                }
            }))
    }
}

fn heading(text: impl Into<SharedString>) -> impl IntoElement {
    label(text, 10., QUIET).font_weight(gpui::FontWeight::BOLD)
}

fn line() -> impl IntoElement {
    div().h(px(1.)).w_full().flex_none().bg(color(SECTION_LINE))
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = div().flex_none().pt(px(11.)).pl(px(11.)).pr(px(10.)).child(
            div()
                .id("search")
                .key_context("FileSearch")
                .on_action(
                    cx.listener(|this, _: &::menu::Confirm, window, cx| {
                        this.open_picked(window, cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &::menu::Cancel, window, cx| {
                    this.end_search(window, cx);
                    cx.emit(SidebarEvent::Leave);
                }))
                .on_action(cx.listener(|this, _: &::menu::SelectNext, _, cx| this.pick(true, cx)))
                .on_action(
                    cx.listener(|this, _: &::menu::SelectPrevious, _, cx| this.pick(false, cx)),
                )
                .flex()
                .items_center()
                .h(px(32.))
                .pl(px(9.))
                .pr(px(6.))
                .gap(px(8.))
                .rounded(px(5.))
                .border_1()
                .border_color(color(OUTLINE))
                .bg(color(EDITOR))
                .cursor_text()
                .child(icon("magnify", 15., QUIET))
                .child(div().flex_1().min_w_0().child(self.search.clone()))
                .when(self.searching, |search| {
                    search.child(
                        icon_button("end-search", "close", 20., 12., QUIET).on_click(
                            cx.listener(|this, _, window, cx| this.end_search(window, cx)),
                        ),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    let focus = this.search.focus_handle(cx);
                    window.focus(&focus, cx);
                })),
        );
        let sidebar = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(PANEL))
            .border_r_1()
            .border_color(color(SIDEBAR_LINE))
            .child(search);
        if self.searching {
            let count = self.rows.len();
            return sidebar
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(30.))
                        .pl(px(13.))
                        .child(heading(match count {
                            0 => "NO FILE HAS THAT NAME".to_string(),
                            MOST_RESULTS => format!("FIRST {count} FILES"),
                            1 => "1 FILE".to_string(),
                            _ => format!("{count} FILES"),
                        })),
                )
                .child(self.tree(cx))
                .children(self.menu.as_ref().map(Menu::element));
        }
        let root = self
            .root(cx)
            .unwrap_or_else(|| self.chosen.as_ref().unwrap_or(&self.scripts).clone());
        let empty_folder = self.rows.is_empty()
            && self.folder.as_ref().is_some_and(|folder| {
                let root = folder.read(cx).root_entry();
                root.is_some_and(|root| root.kind == EntryKind::Dir)
            });
        let folder_name = match root.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => root.display().to_string(),
        };
        let folders_at = self.folders_at.clone();
        let menu_at = self.menu.as_ref().map(|menu| menu.at);
        let folders_open = menu_at == Some(folders_at.get());
        let room = MOST_RECENTS.saturating_sub(self.favourites.len());
        let recents: Vec<_> = self
            .favourites
            .iter()
            .map(|path| (path, true))
            .chain(self.recents.iter().take(room).map(|path| (path, false)))
            .map(|(path, favourite)| self.recent(path, favourite, cx).into_any_element())
            .collect();
        let empty = recents.is_empty();
        sidebar
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(30.))
                    .pl(px(13.))
                    .pt(px(1.))
                    .gap(px(7.))
                    .child(icon("history", 13., QUIET))
                    .child(heading("RECENTS")),
            )
            .child(
                div()
                    .id("recents")
                    .flex()
                    .flex_col()
                    .flex_shrink(1.)
                    // Always the same height: the list below must not move when a file is opened.
                    .h(px(324.))
                    .min_h(px(46.))
                    .overflow_y_scroll()
                    .children(recents)
                    .when(empty, |recents| {
                        recents.child(
                            label("Files you open show up here.", 11., QUIET)
                                .pt(px(4.))
                                .pl(px(13.)),
                        )
                    }),
            )
            .child(line())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(42.))
                    .pl(px(11.))
                    .pr(px(10.))
                    .gap(px(5.))
                    .child(self.new_button("new-file", "+ New File", Purpose::File, cx))
                    .child(self.new_button("new-folder", "New Folder", Purpose::Folder, cx)),
            )
            .child(line())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .h(px(35.))
                    .pt(px(4.))
                    .pl(px(12.))
                    .pr(px(11.))
                    .child(
                        div()
                            .id("folders")
                            .relative()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .h(px(23.))
                            .ml(px(-6.))
                            .px(px(6.))
                            .gap(px(3.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .when(folders_open, |button| button.bg(color(HOVER)))
                            .hover(|style| style.bg(color(HOVER)))
                            .child(
                                label(folder_name, 10., QUIET)
                                    .font_weight(FontWeight::BOLD)
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(icon("chevron-down", 12., QUIET))
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        folders_at.set(bounds.bottom_left() + point(px(0.), px(3.)))
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .when(!folders_open, |button| {
                                button
                                    .tooltip(Tooltip::text(short_path(&root).display().to_string()))
                            })
                            .capture_any_mouse_down(cx.listener(move |this, _, _, _| {
                                this.folders_were_open = folders_open
                            }))
                            .on_click(cx.listener(|this, _, window, cx| {
                                // The press on the button already closed it.
                                if !this.folders_were_open {
                                    this.folders_menu(window, cx);
                                }
                            })),
                    )
                    .child(
                        icon_button("open-folder", "folder-outline", 23., 13., QUIET)
                            .tooltip(Tooltip::text("Open in file manager"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(root) = this.root(cx) {
                                    cx.open_with_system(&root);
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(90.))
                    .child(self.tree(cx))
                    .when(empty_folder, |tree| {
                        tree.child(
                            label("This folder is empty.", 11., QUIET)
                                .absolute()
                                .pt(px(4.))
                                .pl(px(13.)),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            let Some(root) = this.root(cx) else { return };
                            let me = cx.entity();
                            let folder = root.clone();
                            let new_file = window.handler_for(&me, move |this, window, cx| {
                                this.ask_name(Purpose::File(root.clone()), window, cx)
                            });
                            let new_folder = window.handler_for(&me, move |this, window, cx| {
                                this.ask_name(Purpose::Folder(folder.clone()), window, cx)
                            });
                            this.open_menu(event.position, window, cx, move |menu| {
                                menu.entry("New file", None, new_file).entry(
                                    "New folder",
                                    None,
                                    new_folder,
                                )
                            });
                        }),
                    ),
            )
            .children(self.menu.as_ref().map(Menu::element))
    }
}
