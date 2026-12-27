// SPDX-License-Identifier: GPL-3.0-or-later
//! Jump hints: every word in view gets two letters, typing them puts the cursor there.
//! After Zed's `vim::HelixJumpToWord`, whose labels the editor draws.

use editor::display_map::HighlightKey;
use editor::{
    Anchor, Editor, MultiBufferOffset, NavigationOverlayKey, NavigationOverlayLabel,
    NavigationTargetOverlay, ToOffset as _,
};
use gpui::{Context, HighlightStyle, Window, px};

use crate::look::*;

const LETTERS: &[u8; 26] = b"abcdefghijklmnopqrstuvwxyz";
/// Zed's vim mode isn't here, so its key is free. Below the labels, which must win.
const REST: HighlightKey = HighlightKey::VimExchange;

struct Labels;
fn labels() -> NavigationOverlayKey {
    NavigationOverlayKey::unique::<Labels>()
}

pub struct Target {
    pub letters: String,
    pub at: Anchor,
    overlay: NavigationTargetOverlay,
}

/// The words in view, the ones near the cursor first.
pub fn targets(editor: &mut Editor, window: &mut Window, cx: &mut Context<Editor>) -> Vec<Target> {
    let display = editor.snapshot(window, cx).display_snapshot;
    let buffer = display.buffer_snapshot();
    let view = editor.multi_buffer_visible_range(&display, cx);
    let start = view.start.to_offset(buffer).0;
    let text: String = buffer.text_for_range(view).collect();
    let cursor = editor
        .selections
        .newest::<MultiBufferOffset>(&display)
        .head()
        .0;

    // Start, end of its first two letters, end.
    let mut words: Vec<(usize, usize, usize)> = Vec::new();
    let mut word: Option<(usize, usize, usize)> = None;
    for (index, char) in text.char_indices() {
        let (from, to) = (start + index, start + index + char.len_utf8());
        if char == '_' || char.is_alphanumeric() {
            word = Some(match word {
                None => (from, from, to),
                Some((first, two, _)) if two == first => (first, to, to),
                Some((first, two, _)) => (first, two, to),
            });
        } else {
            words.extend(word.take());
        }
    }
    words.extend(word);
    words.retain(|(first, two, _)| two > first);
    words.sort_by_key(|(first, _, _)| first.abs_diff(cursor));
    words.truncate(LETTERS.len() * LETTERS.len());

    let anchor = |offset| buffer.anchor_after(MultiBufferOffset(offset));
    words
        .into_iter()
        .enumerate()
        .map(|(index, (first, two, end))| {
            let letters: String = [index / LETTERS.len(), index % LETTERS.len()]
                .map(|letter| LETTERS[letter] as char)
                .iter()
                .collect();
            Target {
                at: anchor(first),
                overlay: NavigationTargetOverlay {
                    target_range: anchor(first)..anchor(end),
                    label: NavigationOverlayLabel {
                        text: letters.clone().into(),
                        text_color: color(ACCENT),
                        x_offset: px(0.),
                        scale_factor: 1.,
                    },
                    covered_text_range: Some(anchor(first)..anchor(two)),
                },
                letters,
            }
        })
        .collect()
}

/// Draws them over the faded text.
pub fn show(editor: &mut Editor, targets: &[Target], cx: &mut Context<Editor>) {
    let overlays = targets.iter().map(|target| target.overlay.clone());
    editor.set_navigation_overlays(labels(), overlays.collect(), cx);
    let buffer = editor.buffer().read(cx).snapshot(cx);
    let everything = buffer.anchor_before(MultiBufferOffset(0))..buffer.anchor_after(buffer.len());
    let faded = HighlightStyle {
        fade_out: Some(0.6),
        ..Default::default()
    };
    editor.highlight_text(REST, vec![everything], faded, cx);
}

pub fn hide(editor: &mut Editor, cx: &mut Context<Editor>) {
    editor.clear_navigation_overlays(labels(), cx);
    editor.clear_highlights(REST, cx);
}
