// SPDX-License-Identifier: GPL-3.0-or-later
//! Recents and the scripts folder. Redraws apart from the code.

use std::path::{Path, PathBuf};

use collections::HashSet;
use gpui::{
    Context, Entity, EventEmitter, FontWeight, ListAlignment, ListState, SharedString,
    Subscription, Window, div, list, prelude::*, px,
};
use project::{Project, Worktree};

use crate::look::*;

const MOST_RECENTS: usize = 7;

pub struct OpenFile(pub PathBuf);

struct Row {
    path: PathBuf,
    name: SharedString,
    depth: usize,
    folder: Option<bool>,
}

pub struct Sidebar {
    folder: Option<Entity<Worktree>>,
    open_folders: HashSet<PathBuf>,
    rows: Vec<Row>,
    list: ListState,
    recents: Vec<PathBuf>,
    _changes: Subscription,
}

impl EventEmitter<OpenFile> for Sidebar {}

impl Sidebar {
    pub fn new(project: &Entity<Project>, scripts: PathBuf, cx: &mut Context<Self>) -> Self {
        let changes = cx.subscribe(project, |this, _, event, cx| {
            if matches!(event, project::Event::WorktreeUpdatedEntries(id, _)
                if this.folder.as_ref().is_some_and(|folder| folder.read(cx).id() == *id))
            {
                this.rebuild(cx);
            }
        });
        let folder = project.update(cx, |project, cx| {
            project.find_or_create_worktree(scripts, true, cx)
        });
        cx.spawn(async move |this, cx| {
            let (folder, _) = folder.await?;
            this.update(cx, |this, cx| {
                this.folder = Some(folder);
                this.rebuild(cx);
            })
        })
        .detach_and_log_err(cx);
        Self {
            folder: None,
            open_folders: HashSet::default(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            recents: Vec::new(),
            _changes: changes,
        }
    }

    pub fn opened(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.recents.retain(|recent| recent != path);
        self.recents.insert(0, path.to_path_buf());
        self.recents.truncate(MOST_RECENTS);
        cx.notify();
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        let snapshot = folder.read(cx).snapshot();
        let mut rows = Vec::new();
        let mut folders = vec![(path::rel_path::RelPath::empty_arc(), 0)];
        // Depth first: a folder's rows go right under it.
        while let Some((parent, depth)) = folders.pop() {
            let at = rows
                .iter()
                .position(|row: &Row| row.path == snapshot.absolutize(&parent))
                .map_or(0, |ix| ix + 1);
            let mut found: Vec<Row> = Vec::new();
            for entry in snapshot.child_entries(&parent) {
                let Some(name) = entry.path.file_name().filter(|name| !name.starts_with('.'))
                else {
                    continue;
                };
                let path = snapshot.absolutize(&entry.path);
                let open = entry.is_dir().then(|| self.open_folders.contains(&path));
                if open == Some(true) {
                    folders.push((entry.path.clone(), depth + 1));
                }
                found.push(Row {
                    path,
                    name: name.to_string().into(),
                    depth,
                    folder: open,
                });
            }
            found.sort_by_key(|row| (row.folder.is_none(), row.name.to_lowercase()));
            rows.splice(at..at, found);
        }
        self.list.splice(0..self.rows.len(), rows.len());
        self.rows = rows;
        cx.notify();
    }

    fn toggle(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.open_folders.remove(&path) {
            self.open_folders.insert(path);
        }
        self.rebuild(cx);
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = &self.rows[index];
        let path = row.path.clone();
        let folder = row.folder;
        let is_script = path
            .extension()
            .is_some_and(|ext| ext == "lua" || ext == "luau");
        let (icon_name, hex) = match folder {
            Some(true) => ("chevron-down", QUIET),
            Some(false) => ("chevron-right", QUIET),
            None if is_script => ("code-tags", ACCENT),
            None => ("file-document-outline", QUIET),
        };
        div().w_full().px(px(6.)).child(
            div()
                .id(index)
                .flex()
                .items_center()
                .h(px(if folder.is_some() { 30. } else { 28. }))
                .pl(px(8. + 14. * row.depth as f32))
                .pr(px(6.))
                .gap(px(7.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|style| style.bg(color(EDITOR)))
                .child(icon(icon_name, 12., hex))
                .child(
                    label(row.name.clone(), 12., NORMAL)
                        .truncate()
                        .when(folder.is_some(), |name| {
                            name.font_weight(FontWeight::SEMIBOLD)
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| match folder {
                    Some(_) => this.toggle(path.clone(), cx),
                    None => cx.emit(OpenFile(path.clone())),
                })),
        )
    }

    fn recent(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let path = self.recents[index].clone();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        div()
            .id(("recent", index))
            .flex()
            .items_center()
            .h(px(46.))
            .pb(px(3.))
            .pl(px(15.))
            .pr(px(14.))
            .gap(px(8.))
            .cursor_pointer()
            .hover(|style| style.bg(color(EDITOR)))
            .child(icon("code-tags", 12., QUIET))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(semibold(name, 12., NORMAL).truncate())
                    .child(label(path.to_string_lossy().into_owned(), 10., QUIET).truncate()),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenFile(path.clone()))))
    }
}

fn heading(text: &'static str) -> impl IntoElement {
    semibold(text, 10.5, QUIET)
}

fn raised(id: &'static str, text: &'static str, width: f32) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(width))
        .h(px(26.))
        .rounded(px(4.))
        .border_1()
        .border_color(color(OUTLINE))
        .bg(color(RAISED))
        .child(semibold(text, 11.5, NORMAL))
}

fn plugin(id: &'static str, name: &'static str) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .mx(px(6.))
        .h(px(32.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(SOFT_OUTLINE))
        .pl(px(9.))
        .pr(px(10.))
        .child(div().w(px(4.)).h(px(16.)).rounded(px(2.)).bg(color(HANDLE)))
        .child(space(px(8.)))
        .child(icon("puzzle", 13., QUIET))
        .child(space(px(6.)))
        .child(semibold(name, 11.5, NORMAL))
        .child(div().flex_1())
        .child(icon("chevron-down", 13., QUIET))
}

fn line() -> impl IntoElement {
    div().h(px(1.)).w_full().flex_none().bg(color(0xf1f3f6))
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folder_name = self
            .folder
            .as_ref()
            .and_then(|folder| {
                Some(
                    folder
                        .read(cx)
                        .abs_path()
                        .file_name()?
                        .to_string_lossy()
                        .into_owned(),
                )
            })
            .unwrap_or_else(|| "scripts".into());
        let recents: Vec<_> = (0..self.recents.len())
            .map(|index| self.recent(index, cx).into_any_element())
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(WHITE))
            .border_r_1()
            .border_color(color(0xeff3f7))
            .child(
                div().flex_none().pt(px(11.)).px(px(11.)).child(
                    div()
                        .flex()
                        .items_center()
                        .w(px(211.))
                        .h(px(32.))
                        .pl(px(9.))
                        .gap(px(8.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(color(OUTLINE))
                        .bg(color(EDITOR))
                        .child(icon("magnify", 13., QUIET))
                        .child(label("Search files...", 12., QUIET)),
                ),
            )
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
            .child(div().flex_none().min_h(px(324.)).children(recents))
            .child(line())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(42.))
                    .pl(px(11.))
                    .gap(px(5.))
                    .child(raised("new-file", "+ New File", 103.))
                    .child(raised("new-folder", "New Folder", 103.)),
            )
            .child(line())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(27.))
                    .pl(px(13.))
                    .child(heading("PLUGINS")),
            )
            .child(plugin("plugin-git", "Git"))
            .child(div().h(px(4.)).flex_none())
            .child(plugin("plugin-showcase", "Showcase"))
            .child(div().h(px(8.)).flex_none())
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
                    .pr(px(16.))
                    .child(semibold(folder_name, 10.5, QUIET))
                    .child(icon("folder-outline", 13., QUIET)),
            )
            .child(
                list(
                    self.list.clone(),
                    cx.processor(|this, index: usize, _, cx| {
                        this.row(index, cx).into_any_element()
                    }),
                )
                .flex_1()
                .min_h_0(),
            )
    }
}
