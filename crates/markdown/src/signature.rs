//! Relapse IDE: colours for signatures like `BasePart.Anchored: boolean`. They aren't valid code,
//! so the language's own rules can't read them. The colours are `popup.*` in the theme.

use std::ops::Range;

use gpui::HighlightStyle;
use theme::SyntaxTheme;

/// The language of a code block that is a signature.
pub const LANGUAGE: &str = "signature";

/// `Owner:Name(argument: type): type`, or `Owner.Name: type`.
pub fn highlights(text: &str, theme: &SyntaxTheme) -> Vec<(Range<usize>, HighlightStyle)> {
    styled(parts(text, true), theme)
}

/// Only a type, like `{Player}`.
pub fn type_highlights(text: &str, theme: &SyntaxTheme) -> Vec<(Range<usize>, HighlightStyle)> {
    styled(parts(text, false), theme)
}

fn styled(
    parts: Vec<(Range<usize>, &'static str)>,
    theme: &SyntaxTheme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    parts
        .into_iter()
        .filter_map(|(range, name)| Some((range, theme.style_for_name(name)?)))
        .collect()
}

/// `head`: whether the text starts with what it is about, and not with a type.
pub fn parts(text: &str, mut head: bool) -> Vec<(Range<usize>, &'static str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(first) = text[at..].chars().next() {
        let rest = &text[at..];
        if first == '"' {
            let end = rest[1..].find('"').map_or(text.len(), |end| at + end + 2);
            found.push((at..end, "string"));
            at = end;
            continue;
        }
        if !(first.is_ascii_alphabetic() || first == '_') {
            head &= first != '(';
            at += first.len_utf8();
            continue;
        }
        let end = rest
            .find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
            .map_or(text.len(), |end| at + end);
        let mut after = text[end..].chars();
        let (next, then) = (after.next(), after.next());
        let owner = next == Some('.') || next == Some(':') && then.is_some_and(|c| c != ' ');
        let name = if !head {
            // An argument's or a field's name stays plain.
            (next != Some(':')).then_some("popup.type")
        } else if &text[at..end] == "local" && next == Some(' ') {
            Some("keyword")
        } else if owner {
            Some("popup.type")
        } else {
            head = false;
            Some(if matches!(next, Some('(' | '<')) {
                "popup.function"
            } else {
                "popup.property"
            })
        };
        if let Some(name) = name {
            found.push((at..end, name));
        }
        at = end;
    }
    found
}
