// SPDX-License-Identifier: GPL-3.0-or-later
//! Syntax errors from Luau's own parser, and warnings from luau-lsp.

use std::collections::HashSet;

use gpui::{App, Entity, SharedString};
use language::{
    Bias, Buffer, BufferSnapshot, Diagnostic, DiagnosticEntry, DiagnosticSet, DiagnosticSeverity,
    Point, PointUtf16, ToPointUtf16 as _, Unclipped,
};
use lsp::LanguageServerId;

/// The editor files problems by who found them; this is us.
const US: LanguageServerId = LanguageServerId(0);
/// And luau-lsp.
pub const LUAU_LSP: usize = 1;
const MOST: usize = 50;

pub struct Problem {
    pub buffer: Entity<Buffer>,
    pub file: SharedString,
    pub at: Point,
    pub error: bool,
    pub text: SharedString,
}

/// Slow for a big file: call it in the background.
pub fn check(snapshot: &BufferSnapshot, wanted: bool) -> DiagnosticSet {
    let found = if wanted {
        luau_syntax::check(&snapshot.text())
    } else {
        Vec::new()
    };
    let place = |(line, column)| {
        snapshot
            .clip_point(Point::new(line, column), Bias::Left)
            .to_point_utf16(snapshot)
    };
    let entries = found
        .into_iter()
        .take(MOST)
        .enumerate()
        .map(|(index, error)| {
            let start = place(error.range.start);
            let mut end = place(error.range.end);
            // Marks at least one character, and never more than the first line.
            if end.row > start.row {
                end = snapshot
                    .clip_point_utf16(Unclipped(PointUtf16::new(start.row, u32::MAX)), Bias::Left);
            }
            if end <= start {
                end = snapshot.clip_point_utf16(
                    Unclipped(PointUtf16::new(start.row, start.column + 1)),
                    Bias::Right,
                );
            }
            DiagnosticEntry::new(
                start..end,
                Diagnostic {
                    severity: DiagnosticSeverity::ERROR,
                    message: error.text.into(),
                    group_id: index,
                    is_primary: true,
                    ..Default::default()
                },
            )
        });
    DiagnosticSet::new(entries, snapshot)
}

pub fn set(buffer: &Entity<Buffer>, found: DiagnosticSet, cx: &mut App) {
    buffer.update(cx, |buffer, cx| buffer.update_diagnostics(US, found, cx));
}

/// Warnings that are about taste, or are wrong for scripts that run in somebody else's game.
const NOISE: &[&str] = &[
    "DeprecatedApi",
    "DeprecatedGlobal",
    "GlobalUsedAsLocal",
    "LocalShadow",
    "SameLineStatement",
    "MultiLineStatement",
    "CommentDirective",
    "ImplicitReturn",
    "BuiltinGlobalWrite",
];

/// Replaces the warnings with what luau-lsp found.
pub fn set_warnings(buffer: &Entity<Buffer>, found: &[lsp::Diagnostic], cx: &mut App) {
    // It can't tell much about a script that has syntax errors: the last warnings stay.
    if found
        .iter()
        .any(|found| found.message.as_str().starts_with("SyntaxError"))
    {
        return;
    }
    let snapshot = buffer.read(cx).snapshot();
    let from = LanguageServerId(LUAU_LSP);
    let unknown = unknown_globals(&snapshot, found);
    let entries: Vec<_> = found
        .iter()
        .filter_map(|found| {
            let (kind, text) = found.message.as_str().split_once(": ")?;
            let unused = kind.ends_with("Unused");
            let text = if let Some(name) = unknown_global(found) {
                if !unknown.contains(name) {
                    return None;
                }
                format!("There is no '{name}'")
            } else if kind == "TypeError" {
                // The rest of what it says about types is wrong too often in untyped scripts.
                text.strip_prefix("Invalid ")
                    .filter(|text| {
                        text.starts_with("service name") || text.starts_with("class name")
                    })
                    .map(|text| format!("There is no {}", text.replacen(" name", " called", 1)))?
            } else if NOISE.contains(&kind) {
                return None;
            } else {
                text.split("; prefix with").next()?.to_owned()
            };
            let place = |at: lsp::Position, bias| {
                snapshot.clip_point_utf16(Unclipped(PointUtf16::new(at.line, at.character)), bias)
            };
            Some(DiagnosticEntry::new(
                place(found.range.start, Bias::Left)..place(found.range.end, Bias::Right),
                Diagnostic {
                    // Unused things are only faded in the code.
                    severity: if unused {
                        DiagnosticSeverity::HINT
                    } else {
                        DiagnosticSeverity::WARNING
                    },
                    is_unnecessary: unused,
                    message: text.into(),
                    is_primary: true,
                    ..Default::default()
                },
            ))
        })
        .enumerate()
        .map(|(index, mut entry)| {
            // Apart from the syntax errors' groups.
            entry.diagnostic.group_id = MOST + index;
            entry
        })
        .collect();
    if entries.is_empty() && !snapshot.has_diagnostics() {
        return;
    }
    let found = DiagnosticSet::new(entries, &snapshot);
    buffer.update(cx, |buffer, cx| buffer.update_diagnostics(from, found, cx));
}

fn unknown_global(found: &lsp::Diagnostic) -> Option<&str> {
    // A lint says it in scripts with `--!nocheck`, the type checker in all others.
    let (kind, text) = found.message.as_str().split_once(": ")?;
    if !matches!(kind, "TypeError" | "UnknownGlobal") {
        return None;
    }
    text.strip_prefix("Unknown global '")?.split('\'').next()
}

/// Those that end the script when it gets there: every use calls or indexes them. One that is
/// passed on or tested (`syn and syn.request`), or set through `getgenv().name`, may be missing.
fn unknown_globals<'a>(
    snapshot: &BufferSnapshot,
    found: &'a [lsp::Diagnostic],
) -> HashSet<&'a str> {
    let mut unknown = HashSet::new();
    let mut fine = HashSet::new();
    for found in found {
        let Some(name) = unknown_global(found) else {
            continue;
        };
        let end = PointUtf16::new(found.range.end.line, found.range.end.character);
        let end = snapshot.clip_point_utf16(Unclipped(end), Bias::Right);
        let mut after = snapshot
            .chars_at(end)
            .skip_while(|letter| letter.is_whitespace());
        let used = match (after.next(), after.next()) {
            (Some('.'), next) => next != Some('.'),
            (Some('(' | ':' | '['), _) => true,
            _ => false,
        };
        if used {
            unknown.insert(name);
        } else {
            fine.insert(name);
        }
    }
    unknown.retain(|name| !fine.contains(name));
    if !unknown.is_empty() {
        let text = snapshot.text();
        unknown.retain(|name| {
            ![
                format!(".{name}"),
                format!("\"{name}\""),
                format!("'{name}'"),
            ]
            .iter()
            .any(|set| text.contains(set))
        });
    }
    unknown
}

pub fn list(buffer: &Entity<Buffer>, file: SharedString, cx: &App) -> Vec<Problem> {
    let snapshot = buffer.read(cx).snapshot();
    snapshot
        .diagnostics_in_range::<_, Point>(0..snapshot.len(), false)
        .filter(|entry| entry.diagnostic.is_primary && !entry.diagnostic.is_unnecessary)
        .take(2 * MOST)
        .map(|entry| Problem {
            buffer: buffer.clone(),
            file: file.clone(),
            at: entry.range.start,
            error: entry.diagnostic.severity == DiagnosticSeverity::ERROR,
            text: entry.diagnostic.message.as_ref().to_string().into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_globals_with_and_without_nocheck() {
        let name = |message: &str| {
            let found = lsp::Diagnostic {
                message: message.to_owned().into(),
                ..Default::default()
            };
            unknown_global(&found).map(str::to_owned)
        };
        let rest = "Unknown global 'syn'; consider assigning to it first";
        assert_eq!(name(&format!("TypeError: {rest}")).as_deref(), Some("syn"));
        assert_eq!(
            name(&format!("UnknownGlobal: {rest}")).as_deref(),
            Some("syn")
        );
        assert_eq!(name("LocalUnused: Variable 'a' is never used"), None);
    }
}
