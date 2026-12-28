// SPDX-License-Identifier: GPL-3.0-or-later
//! Relapse IDE: an editor for Relapse, on code copied from Zed (GPL-3.0-or-later).

mod accounts;
mod assets;
mod chain;
mod classes;
mod home;
mod instance;
mod join_target;
mod jump;
mod look;
mod luau;
mod luau_lsp;
mod menu;
mod outline;
mod output;
mod palette;
mod prefs;
mod problems;
mod settings_page;
mod shell;
mod sidebar;
mod state;
mod suggest;

use std::{path::PathBuf, sync::Arc};

use client::{Client, UserStore};
use fs::{Fs, RealFs};
use gpui::{
    App, AppContext as _, Bounds, KeyBinding, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowOptions, px, size,
};
use http_client::{BlockedHttpClient, HttpClientWithUrl};
use language::LanguageRegistry;
use managed_resources::{ManagedResourceStore, ResourcePermission};
use project::{LocalProjectFlags, Project};
use settings::KeymapFile;
use smol::channel::Receiver;

use crate::{
    shell::{
        Bigger, CloseTab, Execute, FindFile, GoToFunction, GoToLine, JumpHints, NewTab, NextTab,
        NormalSize, OpenFile, OpenFolder, OpenPalette, PreviousTab, ReopenTab, Save, Settings,
        Shell, Smaller, ToggleSplit,
    },
    state::State,
};

const APP_ID: &str = "relapse-ide";

fn main() {
    zlog::init();
    zlog::init_output_stderr();
    let files: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(|path| std::path::absolute(&path).unwrap_or_else(|_| path.into()))
        .collect();
    let Some(more_files) = instance::claim(&files) else {
        return;
    };
    let app = gpui_platform::application().with_assets(assets::Assets);
    let fs: Arc<dyn Fs> = RealFs::new(None, app.background_executor());
    app.run(move |cx| start(files, more_files, fs, cx));
}

fn start(files: Vec<PathBuf>, more_files: Receiver<Vec<PathBuf>>, fs: Arc<dyn Fs>, cx: &mut App) {
    release_channel::init(
        env!("CARGO_PKG_VERSION").parse().expect("a valid version"),
        cx,
    );
    cx.set_app_identity(APP_ID, "Relapse IDE");
    cx.set_global(db::AppDatabase::new());
    gpui_tokio::init(cx);
    settings::init(cx);
    <dyn Fs>::set_global(fs.clone(), cx);

    // Nothing copied from Zed can reach the network: no sign-in, telemetry, updates or downloads.
    let http = Arc::new(HttpClientWithUrl::new(
        Arc::new(BlockedHttpClient::new()),
        "http://localhost",
        None,
    ));
    cx.set_http_client(http.clone());
    let client = Client::new(Arc::new(clock::RealSystemClock), http, cx);
    let user_store = cx.new(|cx| UserStore::new(client.clone(), cx));
    let no_downloads = cx.new(|_| {
        ManagedResourceStore::new(Default::default(), |_, _| {
            gpui::Task::ready(ResourcePermission::Denied)
        })
    });

    assets::load_fonts(cx).expect("the built-in fonts load");
    theme_settings::init(theme::LoadThemes::JustBase, cx);
    theme_settings::load_user_theme(
        &theme::ThemeRegistry::global(cx),
        assets::text("themes/relapse.json").as_bytes(),
    )
    .expect("the built-in theme is valid");
    prefs::load(cx);

    Project::init(&client, cx);
    editor::init(cx);
    search::init(cx);
    menu::init(cx);

    let languages = LanguageRegistry::new(cx.background_executor().clone());
    luau::register(&languages).expect("the built-in Luau rules are valid");
    let languages = Arc::new(languages);
    prefs::watch_theme(languages.clone(), cx);
    let project = Project::local(
        client,
        no_downloads,
        user_store,
        languages,
        fs,
        // Our own environment, so no login shell is started to ask for one.
        Some(std::env::vars().collect()),
        LocalProjectFlags {
            init_worktree_trust: false,
            watch_global_configs: false,
        },
        cx,
    );

    // Zed's keys; those for parts we don't have are skipped.
    match KeymapFile::load_asset_allow_partial_failure("keymaps/default-linux.json", cx) {
        Ok(keys) => cx.bind_keys(keys),
        Err(error) => log::error!("keymap: {error:#}"),
    }
    for context in [None, Some("Editor && mode == full")] {
        cx.bind_keys([
            KeyBinding::new("ctrl-s", Save, context),
            KeyBinding::new("ctrl-enter", Execute, context),
            KeyBinding::new("f5", Execute, context),
            KeyBinding::new("ctrl-t", NewTab, context),
            KeyBinding::new("ctrl-n", NewTab, context),
            KeyBinding::new("ctrl-o", OpenFile, context),
            KeyBinding::new("ctrl-k ctrl-o", OpenFolder, context),
            KeyBinding::new("ctrl-w", CloseTab, context),
            KeyBinding::new("ctrl-shift-t", ReopenTab, context),
            KeyBinding::new("ctrl-tab", NextTab, context),
            KeyBinding::new("ctrl-shift-tab", PreviousTab, context),
            KeyBinding::new("ctrl-pagedown", NextTab, context),
            KeyBinding::new("ctrl-pageup", PreviousTab, context),
            KeyBinding::new("ctrl-\\", ToggleSplit, context),
            KeyBinding::new("ctrl-p", FindFile, context),
            KeyBinding::new("ctrl-g", GoToLine, context),
            KeyBinding::new("ctrl-shift-o", GoToFunction, context),
            KeyBinding::new("ctrl-,", Settings, context),
            KeyBinding::new("ctrl-shift-p", OpenPalette, context),
            KeyBinding::new("f1", OpenPalette, context),
            KeyBinding::new("ctrl-;", JumpHints, context),
            KeyBinding::new("ctrl-=", Bigger, context),
            KeyBinding::new("ctrl-+", Bigger, context),
            KeyBinding::new("ctrl--", Smaller, context),
            KeyBinding::new("ctrl-0", NormalSize, context),
        ]);
    }
    for context in [
        "FileSearch > Editor",
        "NameBox > Editor",
        "LineBox > Editor",
        "Palette > Editor",
        "Outline > Editor",
        "OutputFilter > Editor",
    ] {
        cx.bind_keys([
            KeyBinding::new("enter", ::menu::Confirm, Some(context)),
            KeyBinding::new("escape", ::menu::Cancel, Some(context)),
            KeyBinding::new("down", ::menu::SelectNext, Some(context)),
            KeyBinding::new("up", ::menu::SelectPrevious, Some(context)),
        ]);
    }
    let dialog = Some("Dialog");
    cx.bind_keys([
        KeyBinding::new("enter", ::menu::Confirm, dialog),
        KeyBinding::new("escape", ::menu::Cancel, dialog),
        KeyBinding::new("tab", ::menu::SelectNext, dialog),
        KeyBinding::new("left", ::menu::SelectNext, dialog),
        KeyBinding::new("shift-tab", ::menu::SelectPrevious, dialog),
        KeyBinding::new("right", ::menu::SelectPrevious, dialog),
    ]);

    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let state = State::load();
    let (width, height) = state.window;
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(if state.maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            }),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("Relapse IDE".into()),
                ..Default::default()
            }),
            window_background: WindowBackgroundAppearance::Transparent,
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(900.), px(560.))),
            app_id: Some(APP_ID.into()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| Shell::new(project, state, files, more_files, window, cx)),
    );
    cx.spawn(async move |cx| {
        window.await.expect("the window opens");
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}
