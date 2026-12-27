// SPDX-License-Identifier: GPL-3.0-or-later
//! What the editor shows while typing: suggestions, help for a function's arguments, and help under
//! the mouse. From luau-lsp and from the running game.

use std::{collections::HashSet, ops::Range, rc::Rc, sync::Arc, time::Duration};

use editor::{CompletionProvider, Editor, SemanticsProvider};
use futures::FutureExt as _;
use gpui::{App, Context, Entity, Task, Window, prelude::*};
use language::{
    Buffer, BufferRow, BufferSnapshot, CodeLabel, HighlightId, PointUtf16, ToOffset as _,
    ToPointUtf16 as _,
};
use lsp::{CompletionItem, CompletionItemKind, CompletionResponse as Answer, InsertTextFormat};
use project::{
    Completion, CompletionDisplayOptions, CompletionResponse, CompletionSource, HoverBlock,
    HoverBlockKind, lsp_store::CompletionDocumentation,
};
use serde_json::Value;

use crate::{
    chain::{self, Context as Typed},
    luau_lsp::{Look, LuauLsp, completion_params},
    problems,
};

/// How long suggestions wait for the game. A later answer is there the next time.
const WAIT_FOR_GAME: Duration = Duration::from_millis(400);
/// Of the line and the script before the cursor, to find out what is being typed.
const LINE: usize = 2_000;
const ABOVE: usize = 300_000;

const KEYWORDS: &[&str] = &[
    "and", "break", "continue", "do", "else", "elseif", "end", "false", "for", "function", "if",
    "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

pub struct Suggest(pub Entity<LuauLsp>);

pub fn attach(lsp: &Entity<LuauLsp>, editor: &mut Editor) {
    editor.set_completion_provider(Some(Rc::new(Suggest(lsp.clone()))));
    editor.set_semantics_provider(Some(Rc::new(Suggest(lsp.clone()))));
}

fn items(answer: Option<Option<Answer>>) -> Vec<CompletionItem> {
    match answer.flatten() {
        Some(Answer::Array(items)) => items,
        Some(Answer::List(list)) => list.items,
        None => Vec::new(),
    }
}

/// What the game has to say here: the path to ask it about.
fn path(typed: &Typed, snapshot: &BufferSnapshot, line_start: usize) -> Option<Value> {
    let receiver = match typed {
        Typed::Member { receiver, .. } => receiver,
        Typed::Str {
            receiver: Some(receiver),
            callee,
            ..
        } if matches!(callee.as_str(), "FindFirstChild" | "WaitForChild") => receiver,
        _ => return None,
    };
    let from = snapshot.clip_offset(line_start.saturating_sub(ABOVE), language::Bias::Left);
    let above: String = snapshot.text_for_range(from..line_start).collect();
    chain::live_path(&chain::expand(receiver.clone(), &above))
}

struct Build {
    snapshot: BufferSnapshot,
    at: usize,
    typed: Typed,
}

impl Build {
    fn partial(&self) -> &str {
        match &self.typed {
            Typed::Global { partial }
            | Typed::Member { partial, .. }
            | Typed::Str { partial, .. } => partial,
            Typed::Nothing => "",
        }
    }

    fn style(&self, kind: CompletionItemKind) -> Option<HighlightId> {
        let name = match kind {
            CompletionItemKind::KEYWORD => "keyword",
            CompletionItemKind::FUNCTION | CompletionItemKind::METHOD => "function",
            _ => "property",
        };
        self.snapshot
            .language()?
            .grammar()?
            .highlight_id_for_name(name)
    }

    fn completion(
        &self,
        mut item: CompletionItem,
        mut range: Range<usize>,
        note: &str,
    ) -> Completion {
        let after_dot = matches!(self.typed, Typed::Member { colon: false, .. });
        let kind = item.kind.unwrap_or(CompletionItemKind::TEXT);
        let mut new_text = item.insert_text.clone().unwrap_or(item.label.clone());
        let mut snippet = item.insert_text_format == Some(InsertTextFormat::SNIPPET);
        if is_callback(&item.label) {
            (new_text, snippet) = (item.label.clone(), false);
        }
        if snippet {
            let called = self.snapshot.chars_at(self.at).next() == Some('(');
            let no_arguments = (item.label_details.as_ref())
                .is_some_and(|details| details.detail.as_deref() == Some("()"));
            if called {
                (new_text, snippet) = (item.label.clone(), false);
            } else if no_arguments {
                (new_text, snippet) = (format!("{}()", item.label), false);
            }
        }
        if after_dot && is_method(&item) {
            // `part.Destroy()` is an error, so the dot becomes a colon.
            new_text.insert(0, ':');
            range.start -= 1;
            // After what does belong to a dot.
            item.sort_text = Some(format!("~{}", item.sort_text.unwrap_or_default()));
        }
        let runs = self
            .style(kind)
            .map(|style| (0..item.label.len(), style))
            .into_iter()
            .collect();
        let label = CodeLabel::new(format!("{}{note}", item.label), 0..item.label.len(), runs);
        let documentation = match &item.documentation {
            Some(lsp::Documentation::MarkupContent(text)) if !text.value.trim().is_empty() => Some(
                CompletionDocumentation::MultiLineMarkdown(text.value.clone().into()),
            ),
            _ => None,
        };
        let format = if snippet {
            InsertTextFormat::SNIPPET
        } else {
            InsertTextFormat::PLAIN_TEXT
        };
        Completion {
            replace_range: self.snapshot.anchor_before(range.start)
                ..self.snapshot.anchor_after(range.end),
            new_text,
            label,
            documentation,
            source: CompletionSource::Lsp {
                insert_range: None,
                server_id: lsp::LanguageServerId(problems::LUAU_LSP),
                lsp_completion: Box::new(CompletionItem {
                    insert_text_format: Some(format),
                    ..item
                }),
                lsp_defaults: None,
                resolved: true,
            },
            icon_path: None,
            icon_color: None,
            match_start: Some(self.snapshot.anchor_before(self.at - self.partial().len())),
            snippet_deduplication_key: None,
            insert_text_mode: None,
            confirm: None,
            group: None,
        }
    }

    /// A child whose name can't follow a dot goes in as `["My Car"]`, in place of the dot.
    fn child(&self, name: &str, class: &str) -> Completion {
        let start = self.at - self.partial().len();
        let plain = matches!(self.typed, Typed::Str { .. }) || is_name(name);
        let (range, insert) = if plain {
            (start..self.at, name.to_owned())
        } else {
            let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
            (start - 1..self.at, format!("[\"{quoted}\"]"))
        };
        let item = CompletionItem {
            label: name.to_owned(),
            kind: Some(CompletionItemKind::FIELD),
            insert_text: Some(insert),
            // Before everything else that fits as well.
            sort_text: Some("!".into()),
            ..Default::default()
        };
        self.completion(item, range, &format!("  {class}"))
    }

    fn all(self, found: Vec<CompletionItem>, game: Option<Value>) -> Vec<CompletionResponse> {
        let start = self.at - self.partial().len();
        let mut names = HashSet::new();
        let mut completions = Vec::new();
        let colon = matches!(self.typed, Typed::Member { colon: true, .. });
        if let Some(children) = game.as_ref().and_then(|game| game["children"].as_array())
            && !colon
        {
            for child in children {
                let (Some(name), Some(class)) = (child["n"].as_str(), child["c"].as_str()) else {
                    continue;
                };
                // Newlines would break the line, and nobody types those names.
                if !name.is_empty() && !name.contains('\n') && names.insert(name.to_owned()) {
                    completions.push(self.child(name, class));
                }
            }
        }
        for item in found {
            // Children come first, but not in place of a property with that name.
            if !names.insert(item.label.clone()) {
                continue;
            }
            let note = note(&item);
            completions.push(self.completion(item, start..self.at, &note));
        }
        vec![CompletionResponse {
            completions,
            display_options: CompletionDisplayOptions::default(),
            is_incomplete: false,
        }]
    }
}

/// What follows the name in the list: a function's arguments, or a short type.
fn note(item: &CompletionItem) -> String {
    let details = item.label_details.as_ref();
    if let Some(arguments) = details.and_then(|details| details.detail.clone()) {
        return arguments;
    }
    match (item.kind, &item.detail) {
        // A service or class in quotes.
        (Some(CompletionItemKind::CONSTANT), _) => String::new(),
        (Some(CompletionItemKind::FUNCTION | CompletionItemKind::METHOD), _) => "(...)".into(),
        (_, Some(kind)) if kind.len() <= 32 && !kind.contains('\n') => format!("  {kind}"),
        _ => String::new(),
    }
}

/// Whether it needs the object it's called on, going by the types: they have one more argument than
/// there are names for, or the first name is `self`.
fn is_method(item: &CompletionItem) -> bool {
    let (Some(CompletionItemKind::FUNCTION | CompletionItemKind::METHOD), Some(kind)) =
        (item.kind, item.detail.as_deref())
    else {
        return false;
    };
    let names = (item.label_details.as_ref()).and_then(|details| details.detail.as_deref());
    let Some(names) = names else {
        // Several ways to call it, without names. Only Instance's own functions have that.
        return kind.starts_with("((Instance,") && item.label != "new";
    };
    let Some((before, kinds)) = kind.split_once('(') else {
        return false;
    };
    // `string.rep` and the like.
    if before.contains('@') {
        return false;
    }
    let names = arguments(names.trim_start_matches('('));
    names.first() == Some(&"self") || arguments(kinds).len() == names.len() + 1
}

/// What is between the commas, up to the closing parenthesis.
fn arguments(text: &str) -> Vec<&str> {
    let (mut depth, mut start, mut found) = (0, 0, Vec::new());
    for (at, letter) in text.char_indices() {
        match letter {
            '(' | '{' | '<' => depth += 1,
            ')' if depth == 0 => {
                found.push(text[start..at].trim());
                break;
            }
            // Not the end of `->`.
            '>' if text[..at].ends_with('-') => {}
            ')' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                found.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    found.retain(|argument| !argument.is_empty());
    found
}

/// Functions that scripts set, instead of calling them.
fn is_callback(name: &str) -> bool {
    matches!(
        name,
        "OnClientInvoke" | "OnServerInvoke" | "OnInvoke" | "ProcessReceipt"
    )
}

fn is_name(text: &str) -> bool {
    let mut letters = text.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && letters.all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
        && !KEYWORDS.contains(&text)
}

impl CompletionProvider for Suggest {
    fn completions(
        &self,
        buffer: &Entity<Buffer>,
        position: text::Anchor,
        _: editor::CompletionContext,
        _: &mut Window,
        cx: &mut Context<Editor>,
    ) -> Task<anyhow::Result<Vec<CompletionResponse>>> {
        let snapshot = buffer.read(cx).snapshot();
        let at = position.to_offset(&snapshot);
        let point = position.to_point_utf16(&snapshot);
        let line_start = snapshot.point_utf16_to_offset(PointUtf16::new(point.row, 0));
        let from = snapshot.clip_offset(
            line_start.max(at.saturating_sub(LINE)),
            language::Bias::Right,
        );
        let line: String = snapshot.text_for_range(from..at).collect();
        let typed = chain::analyze(&line);
        let (found, look) = self.0.update(cx, |lsp, cx| {
            let found = lsp.ask::<lsp::request::Completion>(buffer, point, completion_params, cx);
            let path = path(&typed, &snapshot, line_start);
            (found, path.and_then(|path| lsp.look(path, cx)))
        });
        let lsp = self.0.downgrade();
        cx.spawn(async move |_, cx| {
            let mut found = match found {
                Some(found) => items(found.await),
                None => Vec::new(),
            };
            let game = match look {
                Some(Look::Known(answer)) => answer,
                Some(Look::Asked(asked)) => {
                    let mut late = cx.background_executor().timer(WAIT_FOR_GAME).fuse();
                    futures::select_biased! {
                        answer = asked.fuse() => answer,
                        _ = late => None,
                    }
                }
                None => None,
            };
            if found.is_empty()
                && let Typed::Member { colon, .. } = &typed
                && let Some(class) = game.as_ref().and_then(|game| game["class"].as_str())
                && let Ok(Some(members)) = lsp.update(cx, |lsp, cx| lsp.members(class, *colon, cx))
            {
                found = items(members.await);
            }
            let build = Build {
                snapshot,
                at,
                typed,
            };
            Ok(cx
                .background_spawn(async move { build.all(found, game) })
                .await)
        })
    }

    fn is_completion_trigger(
        &self,
        _: &Entity<Buffer>,
        _: text::Anchor,
        text: &str,
        trigger_in_words: bool,
        _: &mut Context<Editor>,
    ) -> bool {
        let mut letters = text.chars();
        match (letters.next(), letters.next()) {
            (Some('.' | ':' | '"' | '\''), None) => true,
            (Some(letter), None) => {
                trigger_in_words && (letter.is_ascii_alphabetic() || letter == '_')
            }
            _ => false,
        }
    }

    fn is_whole(&self, word: &str) -> bool {
        KEYWORDS.contains(&word)
    }

    fn show_snippets(&self) -> bool {
        false
    }
}

impl SemanticsProvider for Suggest {
    fn hover(
        &self,
        buffer: &Entity<Buffer>,
        position: text::Anchor,
        cx: &mut App,
    ) -> Option<Task<Option<Vec<project::Hover>>>> {
        let at = position.to_point_utf16(buffer.read(cx));
        let language = buffer.read(cx).language().cloned();
        let asked = self.0.update(cx, |lsp, cx| {
            let params = |at| lsp::HoverParams {
                text_document_position_params: at,
                work_done_progress_params: Default::default(),
            };
            lsp.ask::<lsp::request::HoverRequest>(buffer, at, params, cx)
        })?;
        Some(cx.background_spawn(async move {
            let lsp::HoverContents::Markup(text) = asked.await??.contents else {
                return None;
            };
            // Nothing is known about it.
            if matches!(
                text.value.trim(),
                "```luau\nany\n```" | "```luau\nunknown\n```"
            ) {
                return None;
            }
            Some(vec![project::Hover {
                contents: vec![HoverBlock {
                    text: text.value.replace("\n----------\n", "\n"),
                    kind: HoverBlockKind::Markdown,
                }],
                range: None,
                language,
            }])
        }))
    }

    fn signature_help(
        &self,
        buffer: &Entity<Buffer>,
        position: text::Anchor,
        cx: &mut App,
    ) -> Option<Task<Option<Vec<project::lsp_command::SignatureHelp>>>> {
        let at = position.to_point_utf16(buffer.read(cx));
        let asked = self.0.update(cx, |lsp, cx| {
            let params = |at| lsp::SignatureHelpParams {
                context: None,
                text_document_position_params: at,
                work_done_progress_params: Default::default(),
            };
            lsp.ask::<lsp::request::SignatureHelpRequest>(buffer, at, params, cx)
        })?;
        Some(cx.spawn(async move |cx| {
            let mut help = asked.await??;
            for signature in &mut help.signatures {
                // Empty ones would only draw a line.
                for parameter in signature.parameters.iter_mut().flatten() {
                    parameter.documentation = None;
                }
                if let Some(short) = signature.label.strip_prefix("function ") {
                    shorten(signature, short.to_owned());
                }
            }
            cx.update(|cx| project::lsp_command::SignatureHelp::new(help, None, None, cx))
                .map(|help| vec![help])
        }))
    }

    fn inline_values(
        &self,
        _: Entity<Buffer>,
        _: Range<text::Anchor>,
        _: &mut App,
    ) -> Option<Task<anyhow::Result<Vec<project::InlayHint>>>> {
        None
    }

    fn applicable_inlay_chunks(
        &self,
        _: &Entity<Buffer>,
        _: &[Range<text::Anchor>],
        _: &mut App,
    ) -> Vec<Range<BufferRow>> {
        Vec::new()
    }

    fn invalidate_inlay_hints(&self, _: &collections::HashSet<language::BufferId>, _: &mut App) {}

    fn inlay_hints(
        &self,
        _: project::InvalidationStrategy,
        _: Entity<Buffer>,
        _: Vec<Range<text::Anchor>>,
        _: Option<(clock::Global, collections::HashSet<Range<BufferRow>>)>,
        _: &mut App,
    ) -> Option<
        collections::HashMap<
            Range<BufferRow>,
            Task<anyhow::Result<project::lsp_store::CacheInlayHints>>,
        >,
    > {
        None
    }

    fn semantic_tokens(
        &self,
        _: Entity<Buffer>,
        _: &mut App,
    ) -> Option<
        futures::future::Shared<
            Task<Result<project::lsp_store::BufferSemanticTokens, Arc<anyhow::Error>>>,
        >,
    > {
        None
    }

    fn supports_inlay_hints(&self, _: &Entity<Buffer>, _: &mut App) -> bool {
        false
    }

    fn supports_semantic_tokens(&self, _: &Entity<Buffer>, _: &mut App) -> bool {
        false
    }

    fn document_highlights(
        &self,
        _: &Entity<Buffer>,
        _: text::Anchor,
        _: &mut App,
    ) -> Option<Task<anyhow::Result<Vec<project::DocumentHighlight>>>> {
        None
    }

    fn definitions(
        &self,
        _: &Entity<Buffer>,
        _: text::Anchor,
        _: editor::GotoDefinitionKind,
        _: &mut App,
    ) -> Option<Task<anyhow::Result<Option<Vec<project::LocationLink>>>>> {
        None
    }

    fn range_for_rename(
        &self,
        _: &Entity<Buffer>,
        _: text::Anchor,
        _: &mut App,
    ) -> Task<anyhow::Result<Option<editor::RenameTarget>>> {
        Task::ready(Ok(None))
    }

    fn perform_rename(
        &self,
        _: &Entity<Buffer>,
        _: text::Anchor,
        _: String,
        _: Option<lsp::LanguageServerId>,
        _: &mut App,
    ) -> Option<Task<anyhow::Result<project::ProjectTransaction>>> {
        None
    }
}

/// Without the `function ` in front, which moves where its parameters are.
fn shorten(signature: &mut lsp::SignatureInformation, label: String) {
    let moved = (signature.label.len() - label.len()) as u32;
    signature.label = label;
    for parameter in signature.parameters.iter_mut().flatten() {
        if let lsp::ParameterLabel::LabelOffsets(offsets) = &mut parameter.label {
            *offsets = offsets.map(|offset| offset.saturating_sub(moved));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn methods() {
        let item = |names: Option<&str>, kind: &str| CompletionItem {
            label: "name".into(),
            kind: Some(CompletionItemKind::FUNCTION),
            detail: Some(kind.into()),
            label_details: names.map(|names| lsp::CompletionItemLabelDetails {
                detail: Some(names.into()),
                description: None,
            }),
            ..Default::default()
        };
        // As luau-lsp says them.
        for (names, kind, method) in [
            (Some("()"), "(Instance) -> Instance", true),
            (
                Some("(name, recursive)"),
                "(Instance, string, boolean?) -> Instance?",
                true,
            ),
            (
                Some("(self, callback)"),
                "(RBXScriptSignal<Instance>, (Instance) -> ()) -> RBXScriptConnection",
                true,
            ),
            (
                Some("(...any)"),
                "(RemoteFunction, ...any) -> (...any)",
                true,
            ),
            (
                None,
                "((Instance, string) -> Instance) & ((Instance, string, number) -> Instance?)",
                true,
            ),
            (Some("(a)"), "(unknown, unknown) -> ()", true),
            (Some("(a)"), "(unknown) -> ()", false),
            (
                Some("(className, parent)"),
                "(string, Instance?) -> Instance",
                false,
            ),
            (
                Some("(at, target, up)"),
                "(Vector3, Vector3, Vector3?) -> CFrame",
                false,
            ),
            (
                Some("(self, _)"),
                "@checked (string, number) -> string",
                false,
            ),
            (
                Some("(func, x)"),
                "((number, number) -> (), {a: number, b: number}) -> ()",
                false,
            ),
            (None, "(() -> CFrame) & ((Vector3) -> CFrame)", false),
        ] {
            assert_eq!(is_method(&item(names, kind)), method, "{names:?} {kind}");
        }
    }
}
