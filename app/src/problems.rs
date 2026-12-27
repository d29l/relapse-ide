// SPDX-License-Identifier: GPL-3.0-or-later
//! Syntax errors, from Luau's own parser.

use gpui::{App, Entity, SharedString};
use language::{
    Bias, Buffer, BufferSnapshot, Diagnostic, DiagnosticEntry, DiagnosticSet, DiagnosticSeverity,
    Point, PointUtf16, ToPointUtf16 as _, Unclipped,
};
use lsp::LanguageServerId;

/// The editor files problems by who found them; this is us.
const US: LanguageServerId = LanguageServerId(0);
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

pub fn list(buffer: &Entity<Buffer>, file: SharedString, cx: &App) -> Vec<Problem> {
    let snapshot = buffer.read(cx).snapshot();
    snapshot
        .diagnostics_in_range::<_, Point>(0..snapshot.len(), false)
        .filter(|entry| entry.diagnostic.is_primary)
        .map(|entry| Problem {
            buffer: buffer.clone(),
            file: file.clone(),
            at: entry.range.start,
            error: entry.diagnostic.severity == DiagnosticSeverity::ERROR,
            text: entry.diagnostic.message.as_ref().to_string().into(),
        })
        .collect()
}
