// SPDX-License-Identifier: GPL-3.0-or-later
//! Relapse IDE: an editor for Relapse, on code copied from Zed (GPL-3.0-or-later).

mod assets;
mod look;
mod luau;
mod output;
mod relapse;
mod shell;
mod sidebar;

use std::{path::PathBuf, sync::Arc};

use client::{Client, UserStore};
use fs::{Fs, RealFs};
use gpui::{
    App, AppContext as _, BorrowAppContext as _, Bounds, KeyBinding, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, px, size,
};
use http_client::{BlockedHttpClient, HttpClientWithUrl};
use language::LanguageRegistry;
use managed_resources::{ManagedResourceStore, ResourcePermission};
use project::{LocalProjectFlags, Project};
use settings::{KeymapFile, SettingsStore};

use crate::shell::{CloseTab, Execute, NewTab, Save, Shell, ToggleSplit};

const APP_ID: &str = "relapse-ide";

fn main() {
    zlog::init();
    zlog::init_output_stderr();
    let files: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(|path| std::path::absolute(&path).unwrap_or_else(|_| path.into()))
        .collect();
    let app = gpui_platform::application().with_assets(assets::Assets);
    let fs: Arc<dyn Fs> = RealFs::new(None, app.background_executor());
    app.run(move |cx| start(files, fs, cx));
}

fn start(files: Vec<PathBuf>, fs: Arc<dyn Fs>, cx: &mut App) {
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
    let settings = assets::text("settings.json");
    let result =
        cx.update_global(|store: &mut SettingsStore, cx| store.set_user_settings(&settings, cx));
    if let Some(error) = result.parse_error() {
        log::error!("built-in settings: {error}");
    }

    Project::init(&client, cx);
    editor::init(cx);

    let languages = LanguageRegistry::new(cx.background_executor().clone());
    luau::register(&languages).expect("the built-in Luau rules are valid");
    languages.set_theme(theme::GlobalTheme::theme(cx).clone());
    let project = Project::local(
        client,
        no_downloads,
        user_store,
        Arc::new(languages),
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
            KeyBinding::new("ctrl-w", CloseTab, context),
            KeyBinding::new("ctrl-\\", ToggleSplit, context),
        ]);
    }

    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    let bounds = Bounds::centered(None, size(px(1560.), px(1051.)), cx);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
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
        |window, cx| cx.new(|cx| Shell::new(project, files, window, cx)),
    );
    cx.spawn(async move |cx| {
        window.await.expect("the window opens");
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}
