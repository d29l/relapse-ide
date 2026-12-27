// SPDX-License-Identifier: GPL-3.0-or-later
//! luau-lsp: knows Roblox, Relapse's functions and the script itself. It runs beside the app and is
//! told about every open tab, saved or not. It isn't part of the app: it's downloaded once.

use std::{
    collections::HashMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use futures::FutureExt as _;
use gpui::{Context, Entity, EntityId, EventEmitter, Subscription, Task, WeakEntity, prelude::*};
use language::{Buffer, PointUtf16, point_to_lsp};
use lsp::{
    LanguageServer, LanguageServerBinary, LanguageServerId, LanguageServerName, Uri, notification,
    request,
};
use parking_lot::Mutex;
use relapse_sdk::link::Lookups;
use rust_embed::RustEmbed;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use sum_tree::Dimensions;

use crate::{prefs::Prefs, problems};

const VERSION: &str = "1.71.0";
#[cfg(target_arch = "x86_64")]
const DOWNLOAD: (&str, &str) = (
    "luau-lsp-linux-x86_64.zip",
    "8da6ed202c577bca5907ba40d43eb8f50c8807f427a866622c8831fdc11418c2",
);
#[cfg(target_arch = "aarch64")]
const DOWNLOAD: (&str, &str) = (
    "luau-lsp-linux-arm64.zip",
    "840f1a91119fccf677bedebc695bc7ec74cb72be130cab890d7dcc733517036b",
);
/// Bigger scripts are left out: checking one would take many seconds.
const BIGGEST: usize = 2_000_000;
/// After the last key, before the script is checked.
const PAUSE: Duration = Duration::from_millis(400);
const PATIENCE: Duration = Duration::from_secs(8);
/// How long an answer from the game is used without asking again.
const FRESH: Duration = Duration::from_millis(2500);

#[derive(RustEmbed)]
#[folder = "languages/roblox"]
struct Rules;

pub fn rules(name: &str) -> String {
    let file = Rules::get(name).unwrap_or_else(|| panic!("missing {name}"));
    String::from_utf8(file.data.into_owned()).expect("the rules are UTF-8")
}

struct Document {
    buffer: WeakEntity<Buffer>,
    uri: Uri,
    version: i32,
    /// What luau-lsp knows of it.
    sent: Option<text::BufferSnapshot>,
    check: Option<Task<()>>,
    _released: Subscription,
}

enum State {
    Off,
    Starting(#[allow(dead_code)] Task<()>),
    Running(Arc<LanguageServer>),
    Failed,
}

pub struct LuauLsp {
    state: State,
    documents: HashMap<EntityId, Document>,
    opened: usize,
    started: Option<Instant>,
    game: Option<(Lookups, PathBuf)>,
    seen: HashMap<(PathBuf, String), (Instant, Option<Value>)>,
    _prefs: Subscription,
}

/// A line for the output: its level and text.
pub struct Said(pub &'static str, pub String);

impl EventEmitter<Said> for LuauLsp {}

/// What the game says about a path.
pub enum Look {
    Known(Option<Value>),
    Asked(Task<Option<Value>>),
}

impl LuauLsp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            state: State::Off,
            documents: HashMap::new(),
            opened: 0,
            started: None,
            game: None,
            seen: HashMap::new(),
            _prefs: cx.observe_global::<Prefs>(Self::prefs_changed),
        }
    }

    fn prefs_changed(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<EntityId> = self.documents.keys().copied().collect();
        if cx.global::<Prefs>().suggestions {
            self.start(cx);
        } else if !matches!(self.state, State::Off) {
            self.state = State::Off;
            self.started = None;
            for document in self.documents.values_mut() {
                document.sent = None;
            }
        }
        for id in ids {
            self.check_soon(id, cx);
        }
    }

    /// Called when a tab is opened, and after every change to it.
    pub fn changed(&mut self, buffer: &Entity<Buffer>, cx: &mut Context<Self>) {
        let id = buffer.entity_id();
        let read = buffer.read(cx);
        let luau = read
            .language()
            .is_some_and(|language| language.name().as_ref() == "Luau");
        if !luau || read.len() > BIGGEST {
            self.forget(id);
            return;
        }
        if !self.documents.contains_key(&id) {
            self.opened += 1;
            // No such file: luau-lsp only reads what it's sent.
            let uri = format!("file:///relapse-ide/{}.luau", self.opened);
            let document = Document {
                buffer: buffer.downgrade(),
                uri: uri.parse().expect("a valid address"),
                version: 0,
                sent: None,
                check: None,
                _released: cx.observe_release(buffer, move |this, _, _| this.forget(id)),
            };
            self.documents.insert(id, document);
        }
        self.start(cx);
        self.check_soon(id, cx);
    }

    fn forget(&mut self, id: EntityId) {
        if let Some(document) = self.documents.remove(&id)
            && document.sent.is_some()
            && let State::Running(server) = &self.state
        {
            let closed = lsp::DidCloseTextDocumentParams {
                text_document: lsp::TextDocumentIdentifier::new(document.uri),
            };
            server
                .notify::<notification::DidCloseTextDocument>(closed)
                .ok();
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        // Tests and packagers bring their own. Empty: none.
        let own = std::env::var_os("RELAPSE_IDE_LUAU_LSP").map(PathBuf::from);
        if !matches!(self.state, State::Off)
            || self.documents.is_empty()
            || !cx.global::<Prefs>().suggestions
            || own.as_ref().is_some_and(|own| own.as_os_str().is_empty())
        {
            return;
        }
        self.started = Some(Instant::now());
        self.state = State::Starting(cx.spawn(async move |this, cx| {
            let result = async {
                let folder = paths::data_dir().join("luau-lsp");
                let program = own.unwrap_or_else(|| folder.join(VERSION).join("luau-lsp"));
                let missing = !program.exists();
                if missing {
                    this.update(cx, |_, cx| {
                        cx.emit(Said(
                            "info",
                            format!(
                                "Getting luau-lsp {VERSION} for suggestions (5 MB, only this once)."
                            ),
                        ))
                    })?;
                }
                cx.background_spawn({
                    let (folder, program) = (folder.clone(), program.clone());
                    async move {
                        write_rules(&folder)?;
                        if missing {
                            smol::unblock(move || download(&program)).await?;
                        }
                        anyhow::Ok(())
                    }
                })
                .await?;
                let server = run(&program, &folder, cx).await?;
                anyhow::Ok((server, missing))
            }
            .await;
            this.update(cx, |this, cx| match result {
                Ok((server, downloaded)) => {
                    this.state = State::Running(server);
                    if downloaded {
                        cx.emit(Said("info", "Suggestions are ready.".into()));
                    }
                    let ids: Vec<EntityId> = this.documents.keys().copied().collect();
                    for id in ids {
                        this.check_soon(id, cx);
                    }
                }
                Err(error) => {
                    this.state = State::Failed;
                    let text = format!(
                        "No suggestions: {error:#}. Switch Suggestions off and on in Settings to try again."
                    );
                    cx.emit(Said("warn", text));
                }
            })
            .ok();
        }));
    }

    /// It ended by itself. Once in a while that's fine; it isn't when it can't stay up.
    fn ended(&mut self, server: &Arc<LanguageServer>, cx: &mut Context<Self>) {
        if !matches!(&self.state, State::Running(running) if Arc::ptr_eq(running, server)) {
            return;
        }
        for document in self.documents.values_mut() {
            document.sent = None;
        }
        if self
            .started
            .is_some_and(|started| started.elapsed() > Duration::from_secs(30))
        {
            self.state = State::Off;
            self.start(cx);
        } else {
            self.state = State::Failed;
            cx.emit(Said(
                "warn",
                "luau-lsp stopped, so there are no suggestions until the next start.".into(),
            ));
        }
    }

    /// Tells luau-lsp what changed, and what it calls this script.
    fn sync(
        &mut self,
        buffer: &Entity<Buffer>,
        cx: &mut Context<Self>,
    ) -> Option<(Arc<LanguageServer>, lsp::TextDocumentIdentifier)> {
        let State::Running(server) = &self.state else {
            return None;
        };
        let document = self.documents.get_mut(&buffer.entity_id())?;
        let now = buffer.read(cx).text_snapshot();
        match &document.sent {
            Some(sent) if sent.version() == now.version() => {}
            Some(sent) => {
                document.version += 1;
                let content_changes = now
                    .edits_since::<Dimensions<PointUtf16, usize>>(sent.version())
                    .map(|edit| {
                        let start = edit.new.start.0;
                        let end = start + (edit.old.end.0 - edit.old.start.0);
                        lsp::TextDocumentContentChangeEvent {
                            range: Some(lsp::Range::new(point_to_lsp(start), point_to_lsp(end))),
                            range_length: None,
                            text: now
                                .text_for_range(edit.new.start.1..edit.new.end.1)
                                .collect(),
                        }
                    })
                    .collect();
                let changed = lsp::DidChangeTextDocumentParams {
                    text_document: lsp::VersionedTextDocumentIdentifier::new(
                        document.uri.clone(),
                        document.version,
                    ),
                    content_changes,
                };
                server
                    .notify::<notification::DidChangeTextDocument>(changed)
                    .ok()?;
            }
            None => {
                document.version += 1;
                let opened = lsp::DidOpenTextDocumentParams {
                    text_document: lsp::TextDocumentItem::new(
                        document.uri.clone(),
                        "luau".into(),
                        document.version,
                        now.text(),
                    ),
                };
                server
                    .notify::<notification::DidOpenTextDocument>(opened)
                    .ok()?;
            }
        }
        document.sent = Some(now);
        Some((
            server.clone(),
            lsp::TextDocumentIdentifier::new(document.uri.clone()),
        ))
    }

    /// Asks about a place in a script.
    pub fn ask<R: request::Request + 'static>(
        &mut self,
        buffer: &Entity<Buffer>,
        at: PointUtf16,
        params: impl FnOnce(lsp::TextDocumentPositionParams) -> R::Params,
        cx: &mut Context<Self>,
    ) -> Option<Task<Option<R::Result>>>
    where
        R::Result: 'static + Send,
        R::Params: 'static + Send,
    {
        let (server, document) = self.sync(buffer, cx)?;
        let at = lsp::TextDocumentPositionParams::new(document, point_to_lsp(at));
        Some(self.request::<R>(server, params(at), cx))
    }

    fn request<R: request::Request + 'static>(
        &self,
        server: Arc<LanguageServer>,
        params: R::Params,
        cx: &mut Context<Self>,
    ) -> Task<Option<R::Result>>
    where
        R::Result: 'static + Send,
        R::Params: 'static + Send,
    {
        let asked = server.request::<R>(params, PATIENCE);
        cx.spawn(async move |this, cx| match asked.await {
            util::ConnectionResult::Result(Ok(answer)) => Some(answer),
            util::ConnectionResult::ConnectionReset => {
                this.update(cx, |this, cx| this.ended(&server, cx)).ok();
                None
            }
            util::ConnectionResult::Timeout => None,
            util::ConnectionResult::Result(Err(error)) => {
                log::info!("luau-lsp: {error:#}");
                // What our copy of `LanguageServer` says for every request after its end.
                if error.to_string() == "server shut down" {
                    this.update(cx, |this, cx| this.ended(&server, cx)).ok();
                }
                None
            }
        })
    }

    /// The members of a class, as suggestions, for things only the game knows the class of.
    pub fn members(
        &mut self,
        class: &str,
        colon: bool,
        cx: &mut Context<Self>,
    ) -> Option<Task<Option<Option<lsp::CompletionResponse>>>> {
        let State::Running(server) = &self.state else {
            return None;
        };
        let server = server.clone();
        self.opened += 1;
        let uri: Uri = format!("file:///relapse-ide/class-{}.luau", self.opened)
            .parse()
            .ok()?;
        let text = format!("local x: {class}\nx{}", if colon { ':' } else { '.' });
        let opened = lsp::DidOpenTextDocumentParams {
            text_document: lsp::TextDocumentItem::new(uri.clone(), "luau".into(), 1, text),
        };
        server
            .notify::<notification::DidOpenTextDocument>(opened)
            .ok()?;
        let document = lsp::TextDocumentIdentifier::new(uri);
        let at = lsp::TextDocumentPositionParams::new(document.clone(), lsp::Position::new(1, 2));
        let answer = self.request::<request::Completion>(server.clone(), completion_params(at), cx);
        let closed = lsp::DidCloseTextDocumentParams {
            text_document: document,
        };
        server
            .notify::<notification::DidCloseTextDocument>(closed)
            .ok();
        Some(answer)
    }

    fn check_soon(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(&id) else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let asked = this.update(cx, |this, cx| {
                let buffer = this.documents.get(&id)?.buffer.upgrade()?;
                if !cx.global::<Prefs>().problems || !cx.global::<Prefs>().suggestions {
                    problems::set_warnings(&buffer, &[], cx);
                    return None;
                }
                let (server, text_document) = this.sync(&buffer, cx)?;
                let params = lsp::DocumentDiagnosticParams {
                    text_document,
                    identifier: None,
                    previous_result_id: None,
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                };
                let version = buffer.read(cx).version();
                let answer = this.request::<request::DocumentDiagnosticRequest>(server, params, cx);
                Some((buffer.downgrade(), version, answer))
            });
            let Ok(Some((buffer, version, answer))) = asked else {
                return;
            };
            let Some(lsp::DocumentDiagnosticReportResult::Report(
                lsp::DocumentDiagnosticReport::Full(report),
            )) = answer.await
            else {
                return;
            };
            cx.update(|cx| {
                if let Some(buffer) = buffer.upgrade()
                    && buffer.read(cx).version() == version
                {
                    problems::set_warnings(
                        &buffer,
                        &report.full_document_diagnostic_report.items,
                        cx,
                    );
                }
            });
        });
        document.check = Some(task);
    }

    // The running game

    pub fn set_game(&mut self, game: Option<(Lookups, PathBuf)>) {
        if self.game.as_ref().map(|game| &game.1) != game.as_ref().map(|game| &game.1) {
            self.seen.clear();
        }
        self.game = game;
    }

    /// Asks the game about a path, unless it said so a moment ago. An older answer is used too, and
    /// renewed for the next time.
    pub fn look(&mut self, path: Value, cx: &mut Context<Self>) -> Option<Look> {
        let (lookups, client) = self.game.clone()?;
        if !cx.global::<Prefs>().from_game {
            return None;
        }
        let key = (client.clone(), path.to_string());
        let known = self.seen.get(&key).cloned();
        if let Some((at, answer)) = &known
            && at.elapsed() < FRESH
        {
            return Some(Look::Known(answer.clone()));
        }
        let asked = lookups.look(&client, path);
        let asked = cx
            .spawn(async move |this, cx| {
                let answer = match asked.await {
                    Ok(answer) => Some(answer).filter(|answer| answer["ok"] == true),
                    Err(error) => {
                        log::info!("asking the game: {error}");
                        return None;
                    }
                };
                this.update(cx, |this, _| {
                    if this.seen.len() > 200 {
                        this.seen.clear();
                    }
                    this.seen.insert(key, (Instant::now(), answer.clone()));
                })
                .ok();
                answer
            })
            .shared();
        // Goes on by itself when nobody waits for it any longer.
        cx.spawn({
            let asked = asked.clone();
            async move |_, _| {
                asked.await;
            }
        })
        .detach();
        Some(match known {
            Some((_, answer)) => Look::Known(answer),
            None => Look::Asked(cx.background_spawn(asked)),
        })
    }
}

pub fn completion_params(at: lsp::TextDocumentPositionParams) -> lsp::CompletionParams {
    lsp::CompletionParams {
        text_document_position: at,
        context: Some(lsp::CompletionContext {
            trigger_kind: lsp::CompletionTriggerKind::INVOKED,
            trigger_character: None,
        }),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    }
}

/// luau-lsp reads what Roblox and Relapse have from files.
fn write_rules(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    for name in Rules::iter() {
        let data = Rules::get(&name).context("missing rules")?.data;
        let (name, data) = match name.strip_suffix(".gz") {
            Some(name) => {
                let mut text = Vec::new();
                flate2::read::GzDecoder::new(&*data).read_to_end(&mut text)?;
                (name, text.into())
            }
            None => (name.as_ref(), data),
        };
        let file = folder.join(name);
        if std::fs::read(&file).is_ok_and(|old| old == *data) {
            continue;
        }
        // Whole or not at all: another copy of the app may be reading it.
        let new = folder.join(format!("{name}.{}", std::process::id()));
        std::fs::write(&new, &data)?;
        std::fs::rename(&new, &file)?;
    }
    Ok(())
}

fn download(program: &Path) -> Result<()> {
    let (name, checksum) = DOWNLOAD;
    let url =
        format!("https://github.com/JohnnyMorganz/luau-lsp/releases/download/{VERSION}/{name}");
    // Picks the cryptography to use, which is in the app already.
    http_client_tls::tls_config();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .https_only(true)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let zip = agent
        .get(&url)
        .call()
        .and_then(|mut answer| {
            answer
                .body_mut()
                .with_config()
                .limit(50_000_000)
                .read_to_vec()
        })
        .context("can't download luau-lsp")?;
    let found = format!("{:x}", Sha256::digest(&zip));
    anyhow::ensure!(
        found == checksum,
        "the downloaded luau-lsp isn't the expected file, so it isn't used"
    );
    let folder = program.parent().context("no folder")?;
    let parent = folder.parent().context("no folder")?;
    let new = parent.join(format!("new-{}", std::process::id()));
    std::fs::create_dir_all(&new)?;
    let unpacked = smol::block_on(util::archive::extract_zip(&new, &*zip))
        .and_then(|()| {
            use std::os::unix::fs::PermissionsExt as _;
            let program = new.join("luau-lsp");
            std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))?;
            if folder.exists() {
                std::fs::remove_dir_all(folder)?;
            }
            std::fs::rename(&new, folder)?;
            Ok(())
        })
        .context("can't unpack luau-lsp");
    if unpacked.is_err() {
        std::fs::remove_dir_all(&new).ok();
    }
    unpacked
}

async fn run(
    program: &Path,
    folder: &Path,
    cx: &mut gpui::AsyncApp,
) -> Result<Arc<LanguageServer>> {
    let file = |name: &str| folder.join(name).display().to_string();
    let binary = LanguageServerBinary {
        path: program.to_owned(),
        arguments: vec![
            "lsp".into(),
            format!("--definitions:@roblox={}", file("roblox.d.luau")).into(),
            format!("--definitions:@relapse={}", file("relapse.d.luau")).into(),
            format!("--docs={}", file("docs.json")).into(),
        ],
        env: None,
    };
    let settings = json!({
        "platform": { "type": "roblox" },
        "sourcemap": { "enabled": false },
        "index": { "enabled": false },
        "completion": {
            "enabled": true,
            "imports": { "enabled": false },
            "fillCallArguments": false,
        },
        "diagnostics": { "strictDatamodelTypes": false },
    });
    let server = LanguageServer::new(
        Arc::new(Mutex::new(None)),
        LanguageServerId(problems::LUAU_LSP),
        LanguageServerName("luau-lsp".into()),
        binary,
        folder,
        None,
        None,
        cx,
    )?;
    server
        .on_request::<request::WorkspaceConfiguration, _, _>({
            let settings = settings.clone();
            move |params, _| {
                let answers = vec![settings.clone(); params.items.len()];
                async move { Ok(answers) }
            }
        })
        .detach();
    server
        .on_request::<request::RegisterCapability, _, _>(|_, _| async { Ok(()) })
        .detach();
    server
        .on_notification::<notification::Progress, _>(|_, _| {})
        .detach();
    server
        .on_notification::<notification::LogMessage, _>(|_, _| {})
        .detach();
    server
        .on_notification::<notification::PublishDiagnostics, _>(|_, _| {})
        .detach();
    let started = cx.update(|cx| {
        // Diagnostics only when asked for: luau-lsp would check the script after every key.
        let mut params = server.default_initialize_params(true, false, cx);
        params.workspace_folders = None;
        #[allow(deprecated)]
        {
            params.root_uri = None;
            params.root_path = None;
        }
        let settings = Arc::new(lsp::DidChangeConfigurationParams { settings });
        server.initialize(params, settings, Duration::from_secs(20), cx)
    });
    started.await
}
