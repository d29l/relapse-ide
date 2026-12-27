// SPDX-License-Identifier: GPL-3.0-or-later
//! What is being typed: `workspace.Map.`, `game:GetService("Players").LocalPlayer:`, or a
//! `local` that stands for one, as a path the running game can look up. From Lapse.

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str { value: String, open: bool },
    Punct(char),
    Other,
}

/// Tokens of one line; `None` when the line ends inside a comment.
fn tokenize(text: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == ' ' || c == '\t' {
            i += 1;
        } else if c == '-' && chars.get(i + 1) == Some(&'-') {
            return None;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            out.push(Tok::Other);
        } else if c == '"' || c == '\'' || c == '`' {
            let mut value = String::new();
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                if chars[j] == '\\' && j + 1 < chars.len() {
                    value.push(chars[j + 1]);
                    j += 2;
                } else {
                    value.push(chars[j]);
                    j += 1;
                }
            }
            if j >= chars.len() {
                out.push(Tok::Str { value, open: true });
                return Some(out);
            }
            out.push(Tok::Str { value, open: false });
            i = j + 1;
        } else if c == '.' && chars.get(i + 1) == Some(&'.') {
            i += if chars.get(i + 2) == Some(&'.') { 3 } else { 2 };
            out.push(Tok::Other);
        } else if c == ':' && chars.get(i + 1) == Some(&':') {
            i += 2;
            out.push(Tok::Other);
        } else if ".:()[]{},=".contains(c) {
            out.push(Tok::Punct(c));
            i += 1;
        } else {
            out.push(Tok::Other);
            i += 1;
        }
    }
    Some(out)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Field(String),
    /// `:name(args)`; each argument is its string literal, if it is one.
    Method(String, Vec<Option<String>>),
    Call,
    Index(Option<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    root: String,
    steps: Vec<Step>,
}

impl Chain {
    pub fn is_enum(&self) -> bool {
        self.root == "Enum"
    }

    /// Its last name, if it ends with one.
    pub fn last(&self) -> Option<&str> {
        match self.steps.last() {
            None => Some(&self.root),
            Some(Step::Field(name)) => Some(name),
            Some(_) => None,
        }
    }
}

fn is_punct(t: Option<&Tok>, c: char) -> bool {
    matches!(t, Some(Tok::Punct(p)) if *p == c)
}

fn match_open(tokens: &[Tok], close: usize, open: char, close_c: char) -> Option<usize> {
    let mut depth = 0;
    for i in (0..=close).rev() {
        if is_punct(tokens.get(i), close_c) {
            depth += 1;
        } else if is_punct(tokens.get(i), open) {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn call_args(tokens: &[Tok], from: usize, to: usize) -> Vec<Option<String>> {
    if from > to {
        return Vec::new();
    }
    let mut out = Vec::new();
    let (mut depth, mut start) = (0, from);
    let push = |a: usize, b: usize, out: &mut Vec<Option<String>>| {
        if a == b {
            if let Some(Tok::Str { value, open: false }) = tokens.get(a) {
                out.push(Some(value.clone()));
                return;
            }
        }
        out.push(None);
    };
    for i in from..=to {
        match &tokens[i] {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => depth -= 1,
            Tok::Punct(',') if depth == 0 => {
                push(start, i.saturating_sub(1), &mut out);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(start, to, &mut out);
    out
}

/// The chain ending at token `last` (inclusive), and where it starts.
fn chain_at(tokens: &[Tok], last: usize) -> Option<(Chain, usize)> {
    // (step, written with a colon)
    let mut rev: Vec<(Step, bool)> = Vec::new();
    let mut i = last as isize;
    while i >= 0 {
        let at = i as usize;
        match &tokens[at] {
            Tok::Punct(')') => {
                let open = match_open(tokens, at, '(', ')')?;
                // A placeholder: `fold` makes it a method's arguments or a call.
                rev.push((
                    Step::Method(
                        String::new(),
                        call_args(tokens, open + 1, at.saturating_sub(1).max(open)),
                    ),
                    false,
                ));
                i = open as isize - 1;
            }
            Tok::Punct(']') => {
                let open = match_open(tokens, at, '[', ']')?;
                let inner = match tokens.get(open + 1) {
                    Some(Tok::Str { value, open: false }) if open + 2 == at => Some(value.clone()),
                    _ => None,
                };
                rev.push((Step::Index(inner), false));
                i = open as isize - 1;
            }
            Tok::Ident(name) => {
                let sep = if at > 0 { tokens.get(at - 1) } else { None };
                if is_punct(sep, '.') || is_punct(sep, ':') {
                    rev.push((Step::Field(name.clone()), is_punct(sep, ':')));
                    i -= 2;
                    continue;
                }
                rev.reverse();
                return Some((fold(name.clone(), rev), at));
            }
            _ => return None,
        }
    }
    None
}

/// Joins `:name` and its `(args)` into one method step; a bare `(args)` is a call.
fn fold(root: String, raw: Vec<(Step, bool)>) -> Chain {
    let mut steps = Vec::new();
    let mut it = raw.into_iter().peekable();
    while let Some((step, colon)) = it.next() {
        match step {
            Step::Field(name) if colon => {
                let args = match it.peek() {
                    Some((Step::Method(n, _), _)) if n.is_empty() => match it.next() {
                        Some((Step::Method(_, args), _)) => args,
                        _ => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                steps.push(Step::Method(name, args));
            }
            Step::Method(n, _) if n.is_empty() => steps.push(Step::Call),
            other => steps.push(other),
        }
    }
    Chain { root, steps }
}

#[derive(Debug, PartialEq)]
pub enum Context {
    Nothing,
    Global {
        partial: String,
    },
    Member {
        receiver: Chain,
        colon: bool,
        partial: String,
    },
    Str {
        receiver: Option<Chain>,
        callee: String,
        partial: String,
    },
}

/// What is being typed at the end of `line` (the text before the cursor).
pub fn analyze(line: &str) -> Context {
    let Some(tokens) = tokenize(line) else {
        return Context::Nothing;
    };
    let n = tokens.len();
    if let Some(Tok::Str { value, open: true }) = tokens.last() {
        if n < 3 || !is_punct(tokens.get(n - 2), '(') {
            return Context::Nothing;
        }
        let Some(Tok::Ident(callee)) = tokens.get(n - 3) else {
            return Context::Nothing;
        };
        let receiver =
            if n >= 5 && (is_punct(tokens.get(n - 4), '.') || is_punct(tokens.get(n - 4), ':')) {
                chain_at(&tokens, n - 5).map(|(c, _)| c)
            } else {
                None
            };
        return Context::Str {
            receiver,
            callee: callee.clone(),
            partial: value.clone(),
        };
    }
    let mut i = n as isize - 1;
    let mut partial = String::new();
    if let Some(Tok::Ident(v)) = tokens.last() {
        if line.ends_with(v.as_str()) {
            partial = v.clone();
            i -= 1;
        }
    }
    let sep = if i >= 0 { tokens.get(i as usize) } else { None };
    if is_punct(sep, '.') || is_punct(sep, ':') {
        if i < 1 {
            return Context::Nothing;
        }
        return match chain_at(&tokens, i as usize - 1) {
            Some((receiver, _)) => Context::Member {
                receiver,
                colon: is_punct(sep, ':'),
                partial,
            },
            None => Context::Nothing,
        };
    }
    if matches!(sep, Some(Tok::Ident(k)) if k == "local" || k == "function") {
        return Context::Nothing;
    }
    if partial.is_empty() {
        return Context::Nothing;
    }
    Context::Global { partial }
}

/// A whole expression such as the right side of `local x = <expr>`.
fn parse_expression(text: &str) -> Option<Chain> {
    let tokens = tokenize(text.trim().trim_end_matches(';'))?;
    if tokens.is_empty() {
        return None;
    }
    let (chain, start) = chain_at(&tokens, tokens.len() - 1)?;
    (start == 0).then_some(chain)
}

/// Replaces a root that is a local (`local Players = game:GetService("Players")`)
/// with what it was set to, looking at the lines above the cursor.
pub fn expand(chain: Chain, above: &str) -> Chain {
    let mut chain = chain;
    for _ in 0..6 {
        if matches!(
            chain.root.as_str(),
            "game" | "workspace" | "Workspace" | "Enum"
        ) {
            break;
        }
        let Some(value) = alias(&chain.root, above) else {
            break;
        };
        let mut steps = value.steps;
        steps.extend(chain.steps);
        chain = Chain {
            root: value.root,
            steps,
        };
    }
    chain
}

fn alias(name: &str, above: &str) -> Option<Chain> {
    for line in above.lines().rev() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("local ") else {
            continue;
        };
        let Some((left, right)) = rest.split_once('=') else {
            continue;
        };
        if right.starts_with('=') || left.trim() != name {
            continue;
        }
        // `lp.Character or lp.CharacterAdded:Wait()`: both are the same thing.
        return parse_expression(right.split(" or ").next()?);
    }
    None
}

/// The chain as a path the DataModel helper understands, if it is one.
pub fn live_path(chain: &Chain) -> Option<Value> {
    if !matches!(chain.root.as_str(), "game" | "workspace" | "Workspace") {
        return None;
    }
    let mut path = vec![json!({ "n": chain.root })];
    for step in &chain.steps {
        path.push(match step {
            Step::Field(n) | Step::Index(Some(n)) => json!({ "n": n }),
            Step::Method(m, args) => match (m.as_str(), args.first().cloned().flatten()) {
                ("GetService" | "FindService", Some(s)) => json!({ "n": s, "k": "service" }),
                ("FindFirstChild" | "WaitForChild", Some(s)) => json!({ "n": s, "k": "child" }),
                _ => return None,
            },
            _ => return None,
        });
    }
    Some(Value::Array(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(line: &str, above: &str) -> Option<Value> {
        match analyze(line) {
            Context::Member { receiver, .. } => live_path(&expand(receiver, above)),
            Context::Str {
                receiver: Some(receiver),
                ..
            } => live_path(&expand(receiver, above)),
            _ => None,
        }
    }

    #[test]
    fn paths() {
        let above = "local Players = game:GetService(\"Players\")\nlocal me = Players.LocalPlayer\n\
                     local char = me.Character or me.CharacterAdded:Wait()\n";
        assert_eq!(
            path("print(char.Hum", above).unwrap(),
            json!([{ "n": "game" }, { "n": "Players", "k": "service" }, { "n": "LocalPlayer" }, { "n": "Character" }])
        );
        assert_eq!(
            path(r#"workspace["Odd name"].Part."#, "").unwrap(),
            json!([{ "n": "workspace" }, { "n": "Odd name" }, { "n": "Part" }])
        );
        assert_eq!(
            path(r#"workspace:WaitForChild("Ma"#, "").unwrap(),
            json!([{ "n": "workspace" }])
        );
        for nothing in [
            "x = 1.",
            "-- game.",
            "local pl",
            "foo.",
            "workspace:GetChildren()[1].",
        ] {
            assert_eq!(path(nothing, above), None, "{nothing}");
        }
    }
}
