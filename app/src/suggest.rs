// SPDX-License-Identifier: GPL-3.0-or-later
//! What the editor shows while typing: suggestions, help for a function's arguments, and help under
//! the mouse. From luau-lsp and from the running game.

use std::{collections::HashSet, ops::Range, rc::Rc, sync::Arc, time::Duration};

use editor::{CompletionProvider, Editor, SemanticsProvider};
use futures::FutureExt as _;
use gpui::{App, BackgroundExecutor, Context, Entity, Task, Window, prelude::*};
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
    classes::CLASSES,
    look::{self, Paint},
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

/// What something in the list is: its icon and colour.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Function,
    Property,
    Event,
    /// In the running game.
    Object,
    Variable,
    Library,
    Class,
    Enum,
    Keyword,
}

impl Kind {
    fn of(item: &CompletionItem, typed: &Typed) -> Self {
        let detail = item.detail.as_deref().unwrap_or_default();
        match item.kind {
            Some(CompletionItemKind::KEYWORD) => Self::Keyword,
            Some(CompletionItemKind::FUNCTION | CompletionItemKind::METHOD) => Self::Function,
            Some(CompletionItemKind::EVENT) => Self::Event,
            _ if matches!(typed, Typed::Member { receiver, .. } if receiver.is_enum()) => {
                Self::Enum
            }
            Some(CompletionItemKind::VARIABLE)
                if detail.starts_with(['{', '(']) || detail.contains("typeof(") =>
            {
                Self::Library
            }
            Some(CompletionItemKind::VARIABLE) if detail.contains(" where ") => Self::Library,
            Some(CompletionItemKind::VARIABLE) => Self::Variable,
            Some(
                CompletionItemKind::CONSTANT
                | CompletionItemKind::CLASS
                | CompletionItemKind::INTERFACE,
            ) => Self::Class,
            _ => Self::Property,
        }
    }

    fn look(self) -> (&'static str, Paint) {
        match self {
            Self::Function => ("function-variant", look::FUNCTION),
            Self::Property => ("tag-outline", look::PROPERTY),
            Self::Event => ("lightning-bolt-outline", look::EVENT),
            Self::Object => ("cube-outline", look::OBJECT),
            Self::Variable => ("variable", look::PROPERTY),
            Self::Library => ("code-braces", look::EVENT),
            Self::Class => ("shape-outline", look::TYPE),
            Self::Enum => ("format-list-bulleted-type", look::TYPE),
            Self::Keyword => ("code-tags", look::ACCENT),
        }
    }
}

async fn wait_for(look: Look, executor: &BackgroundExecutor) -> Option<Value> {
    match look {
        Look::Known(answer) => answer,
        Look::Asked(asked) => {
            let mut late = executor.timer(WAIT_FOR_GAME).fuse();
            futures::select_biased! {
                answer = asked.fuse() => answer,
                _ = late => None,
            }
        }
    }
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

    /// Only keywords are coloured as in the code: for the rest the icon has the colour.
    fn style(&self, kind: Kind) -> Option<HighlightId> {
        let name = match kind {
            Kind::Keyword => "keyword",
            _ => "variable",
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
        kind: Kind,
        note: &str,
        signature: Option<String>,
    ) -> Completion {
        let after_dot = matches!(self.typed, Typed::Member { colon: false, .. });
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
        let help = match &item.documentation {
            Some(lsp::Documentation::MarkupContent(text)) => text.value.trim(),
            _ => "",
        };
        let text = with_help(signature.as_deref(), help);
        let documentation =
            (!text.is_empty()).then(|| CompletionDocumentation::MultiLineMarkdown(text.into()));
        let (icon, paint) = kind.look();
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
            icon_path: Some(format!("{}{icon}.svg", crate::assets::ICONS).into()),
            icon_color: Some(look::color(paint)),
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
        self.completion(item, range, Kind::Object, &format!("\t{class}"), None)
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
        // Whose members these are, for the help beside the list.
        let class = matches!(self.typed, Typed::Member { .. })
            .then(|| {
                let labels = found.iter().map(|item| item.label.as_str()).collect();
                CLASSES.with_members(&labels, colon)
            })
            .flatten();
        for item in found {
            // Children come first, but not in place of a property with that name.
            if !names.insert(item.label.clone()) {
                continue;
            }
            let kind = Kind::of(&item, &self.typed);
            let note = note(&item, kind);
            let signature = self.signature(&item, kind, class);
            completions.push(self.completion(item, start..self.at, kind, &note, signature));
        }
        vec![CompletionResponse {
            completions,
            display_options: CompletionDisplayOptions::default(),
            is_incomplete: false,
        }]
    }
}

/// What follows the name in the list: a function's arguments, and after a tab a short type.
fn note(item: &CompletionItem, kind: Kind) -> String {
    let detail = item.detail.as_deref().unwrap_or_default();
    let (arguments, kind) = match kind {
        Kind::Function => {
            let names = item.label_details.as_ref().and_then(|it| it.detail.clone());
            let returns = split_function(detail).map_or("", |(_, _, returns)| returns);
            (names.unwrap_or_else(|| "(...)".into()), returns)
        }
        Kind::Property | Kind::Event | Kind::Variable => (String::new(), detail),
        _ => (String::new(), ""),
    };
    let short = kind.len() <= 24 && !kind.contains('\n') && !kind.starts_with(['(', '<']);
    let kind = match kind {
        // Nothing, or nothing known.
        "()" | "nil" | "any" | "unknown" => return arguments,
        kind if short => kind,
        kind if kind.starts_with("RBXScriptSignal") => "RBXScriptSignal",
        _ => return arguments,
    };
    format!("{arguments}\t{kind}")
}

/// `<F>(F, F) -> F` as `<F>`, the text after the first parenthesis, and what it returns.
fn split_function(kind: &str) -> Option<(&str, &str, &str)> {
    let kind = kind.strip_prefix("@checked ").unwrap_or(kind);
    let (generics, rest) = kind.split_once('(')?;
    // Several ways to call it.
    if !(generics.is_empty() || generics.starts_with('<'))
        || kind.starts_with("((") && kind.contains(") & (")
    {
        return None;
    }
    let mut depth = 0;
    for (at, letter) in rest.char_indices() {
        match letter {
            '(' => depth += 1,
            ')' if depth == 0 => {
                return Some((generics, rest, rest[at + 1..].strip_prefix(" -> ")?));
            }
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The help under a signature, or one of the two.
fn with_help(signature: Option<&str>, help: &str) -> String {
    match signature {
        Some(signature) => format!("```signature\n{signature}\n```\n\n{help}")
            .trim_end()
            .to_owned(),
        None => help.to_owned(),
    }
}

impl Build {
    /// What the help beside the list starts with, if it says more than the list.
    fn signature(&self, item: &CompletionItem, kind: Kind, class: Option<&str>) -> Option<String> {
        let name = &item.label;
        let detail = item.detail.as_deref().unwrap_or_default();
        let owner = class.and_then(|class| CLASSES.owner(class, name));
        let receiver = match &self.typed {
            Typed::Member { receiver, .. } => receiver.last(),
            _ => None,
        };
        match kind {
            Kind::Function => {
                let (generics, kinds, returns) = split_function(detail)?;
                let mut kinds = arguments(kinds);
                let details = item.label_details.as_ref()?.detail.as_deref()?;
                let mut names = arguments(details.trim_start_matches('('));
                let before = if is_method(item) {
                    if names.first() == Some(&"self") {
                        names.remove(0);
                    }
                    let own = kinds.remove(0);
                    let own = own.split('<').next().unwrap_or(own);
                    format!("{}:", owner.map_or(own, |(owner, _)| owner))
                } else {
                    receiver.map_or(String::new(), |receiver| format!("{receiver}."))
                };
                let together: Vec<_> = if names.len() == kinds.len() {
                    (names.iter().zip(&kinds))
                        .map(|(name, kind)| match *name {
                            name if name.starts_with("...") || name == "_" => (*kind).to_owned(),
                            name => format!("{name}: {kind}"),
                        })
                        .collect()
                } else {
                    names.into_iter().map(str::to_owned).collect()
                };
                let together = together.join(", ");
                Some(format!("{before}{name}{generics}({together}): {returns}"))
            }
            Kind::Property | Kind::Event => {
                let (owner, declared) = owner?;
                Some(format!("{owner}.{name}: {}", declared.unwrap_or(detail)))
            }
            Kind::Enum => Some(format!("{detail}.{name}")).filter(|_| receiver != Some("Enum")),
            _ => None,
        }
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
                Some(look) => wait_for(look, cx.background_executor()).await,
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

/// The word under the mouse, and the one it belongs to: where that ends, for `part.Anchored`.
struct Under {
    word: String,
    owner: Option<PointUtf16>,
    /// The line up to the end of the word.
    line: String,
    line_start: usize,
}

fn under(snapshot: &BufferSnapshot, at: usize) -> Under {
    let part = |letter: &char| letter.is_ascii_alphanumeric() || *letter == '_';
    let before: usize = snapshot.reversed_chars_at(at).take_while(part).count();
    let after: usize = snapshot.chars_at(at).take_while(part).count();
    let (start, end) = (at - before, at + after);
    let mut dot = snapshot.reversed_chars_at(start);
    let owner = matches!(dot.next(), Some('.' | ':')).then(|| {
        let space = dot.take_while(|letter| letter.is_whitespace());
        let space: usize = space.map(char::len_utf8).sum();
        let last =
            snapshot.clip_offset((start - 1 - space).saturating_sub(1), language::Bias::Left);
        snapshot.offset_to_point_utf16(last)
    });
    let row = snapshot.offset_to_point_utf16(start).row;
    let line_start = snapshot.point_utf16_to_offset(PointUtf16::new(row, 0));
    let from = snapshot.clip_offset(
        line_start.max(end.saturating_sub(LINE)),
        language::Bias::Right,
    );
    Under {
        word: snapshot.text_for_range(start..end).collect(),
        owner,
        line: snapshot.text_for_range(from..end).collect(),
        line_start,
    }
}

/// luau-lsp's answer in its two parts: the code, and the help below it.
fn code_and_help(hover: &str) -> Option<(&str, &str)> {
    let (code, help) = hover.strip_prefix("```luau\n")?.split_once("\n```")?;
    let help = help.trim_start();
    Some((code, help.strip_prefix("----------").unwrap_or(help).trim()))
}

/// The type in `local part: Part`, `type workspace = Workspace` or `Part?`.
fn type_of(code: &str) -> &str {
    let kind = (code
        .strip_prefix("local ")
        .and_then(|rest| rest.split_once(": ")))
    .or_else(|| {
        code.strip_prefix("type ")
            .and_then(|rest| rest.split_once(" = "))
    })
    .map_or(code, |(_, kind)| kind);
    kind.trim_end_matches('?')
}

/// A signature from what luau-lsp says about `word`, which may belong to something of type `owner`.
fn hover_signature(code: &str, word: &str, owner: Option<&str>) -> String {
    /// A whole library or a big table says nothing in a small box.
    const LINES: usize = 12;
    let code = code.replace("@checked ", "");
    if let Some(function) = code.strip_prefix("function ") {
        // `Workspace:Clone(Workspace)`: what it's called on isn't an argument.
        if let Some((head, rest)) = function.split_once('(')
            && let Some((class, _)) = head.split_once(':')
            && let Some(first) = arguments(rest).first().copied()
            && (first == class || first.starts_with("self"))
        {
            let rest = rest[first.len()..].trim_start_matches([',', ' ']);
            return format!("{head}({rest}");
        }
        return function.to_owned();
    }
    let long = code.lines().count() > LINES;
    if let Some((name, kind)) = (code.strip_prefix("type ")).and_then(|rest| rest.split_once(" = "))
    {
        return if long || kind.starts_with('{') {
            name.to_owned()
        } else {
            format!("{name}: {kind}")
        };
    }
    if code.starts_with("local ") {
        return match code.split_once(": ") {
            Some((name, _)) if long => format!("{name}: {{ ... }}"),
            _ => code,
        };
    }
    if let Some(owner) = owner {
        if owner == code && owner.starts_with("Enum.") {
            return format!("{owner}.{word}");
        }
        if let Some((class, kind)) = CLASSES.owner(owner, word) {
            return format!("{class}.{word}: {}", kind.unwrap_or(&code));
        }
    }
    if long {
        return word.to_owned();
    }
    format!("{word}: {code}")
}

impl SemanticsProvider for Suggest {
    fn hover(
        &self,
        buffer: &Entity<Buffer>,
        position: text::Anchor,
        cx: &mut App,
    ) -> Option<Task<Option<Vec<project::Hover>>>> {
        let snapshot = buffer.read(cx).snapshot();
        let at = position.to_point_utf16(&snapshot);
        let under = under(&snapshot, position.to_offset(&snapshot));
        let language = snapshot.language().cloned();
        let ask = |at, cx: &mut App| {
            self.0.update(cx, |lsp, cx| {
                let params = |at| lsp::HoverParams {
                    text_document_position_params: at,
                    work_done_progress_params: Default::default(),
                };
                lsp.ask::<lsp::request::HoverRequest>(buffer, at, params, cx)
            })
        };
        let asked = ask(at, cx)?;
        let owner = under.owner.and_then(|at| ask(at, cx));
        let lsp = self.0.downgrade();
        Some(cx.spawn(async move |cx| {
            let text = |answer: Option<Option<lsp::Hover>>| match answer??.contents {
                lsp::HoverContents::Markup(text) => Some(text.value),
                _ => None,
            };
            let found = text(asked.await)?;
            let owner = match owner {
                Some(owner) => text(owner.await),
                None => None,
            };
            let (code, help) = code_and_help(&found)?;
            let text = if matches!(code, "any" | "unknown") {
                // Only the game knows what `game.Players` is.
                let typed = chain::analyze(&format!("{}.", under.line));
                let path = path(&typed, &snapshot, under.line_start)?;
                let look = lsp.update(cx, |lsp, cx| lsp.look(path, cx)).ok()??;
                let game = wait_for(look, cx.background_executor()).await?;
                let class = game["class"].as_str()?;
                with_help(Some(&format!("{}: {class}", under.word)), help)
            } else if under.word.is_empty() || under.word.starts_with(|c: char| c.is_ascii_digit())
            {
                format!("```luau\n{code}\n```\n\n{help}")
            } else {
                let owner = owner.as_deref().and_then(code_and_help);
                let owner = owner.map(|(code, _)| type_of(code));
                let owner = owner.filter(|owner| owner.starts_with("Enum.") || CLASSES.has(owner));
                with_help(Some(&hover_signature(code, &under.word, owner)), help)
            };
            Some(vec![project::Hover {
                contents: vec![HoverBlock {
                    text,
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
    fn signatures() {
        for (text, expected) in [
            (
                "BasePart.Anchored: boolean",
                "BasePart=type Anchored=property boolean=type",
            ),
            (
                "Instance:FindFirstChild(name: string, deep: boolean?): Instance?",
                "Instance=type FindFirstChild=function string=type boolean=type Instance=type",
            ),
            (
                "hookfunction<F>(original: F): F",
                "hookfunction=function F=type F=type F=type",
            ),
            ("local p: Part", "local=keyword p=property Part=type"),
            ("(a: number) -> ()", "number=type"),
        ] {
            let found: Vec<_> = markdown::signature::parts(text, true)
                .into_iter()
                .map(|(range, name)| {
                    format!("{}={}", &text[range], name.trim_start_matches("popup."))
                })
                .collect();
            assert_eq!(found.join(" "), expected);
        }
    }

    #[test]
    fn hovers() {
        for (code, word, owner, expected) in [
            (
                "boolean",
                "Anchored",
                Some("Part"),
                "BasePart.Anchored: boolean",
            ),
            ("boolean", "Anchored", None, "Anchored: boolean"),
            (
                "Enum.Material",
                "Plastic",
                Some("Enum.Material"),
                "Enum.Material.Plastic",
            ),
            (
                "Enum.Material",
                "Material",
                Some("Part"),
                "BasePart.Material: Enum.Material",
            ),
            ("local part: Part", "part", None, "local part: Part"),
            (
                "type workspace = Workspace",
                "workspace",
                None,
                "workspace: Workspace",
            ),
            ("type math = {\n    abs: number\n}", "math", None, "math"),
            (
                "function DataModel:GetService(DataModel, string): Instance",
                "GetService",
                Some("DataModel"),
                "DataModel:GetService(string): Instance",
            ),
            (
                "function math.floor(n: number): number",
                "floor",
                None,
                "math.floor(n: number): number",
            ),
            (
                "function Part:GetMass(Part): number",
                "GetMass",
                None,
                "Part:GetMass(): number",
            ),
        ] {
            assert_eq!(hover_signature(code, word, owner), expected);
        }
    }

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
