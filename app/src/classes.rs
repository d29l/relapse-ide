// SPDX-License-Identifier: GPL-3.0-or-later
//! Which class a property or function belongs to. luau-lsp doesn't say, but its rules do.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

/// Slow the first time: call it in the background.
pub static CLASSES: LazyLock<Classes> =
    LazyLock::new(|| Classes::read(&crate::luau_lsp::rules("roblox.d.luau")));

struct Member {
    /// None for a function.
    kind: Option<String>,
}

#[derive(Default)]
struct Class {
    parent: Option<String>,
    members: HashMap<String, Member>,
}

#[derive(Default)]
pub struct Classes(HashMap<String, Class>);

impl Classes {
    fn read(rules: &str) -> Self {
        let mut classes = HashMap::new();
        let mut open: Option<(String, Class)> = None;
        for line in rules.lines() {
            if let Some(head) = line.strip_prefix("declare extern type ") {
                let mut words = head.split_whitespace();
                let name = words.next().unwrap_or_default().to_owned();
                let parent = match words.next() {
                    Some("extends") => words.next().map(str::to_owned),
                    _ => None,
                };
                let class = Class {
                    parent,
                    ..Default::default()
                };
                if line.ends_with(" end") {
                    classes.insert(name, class);
                } else {
                    open = Some((name, class));
                }
            } else if line == "end" {
                classes.extend(open.take());
            } else if let Some((_, class)) = &mut open {
                let line = line.trim_start();
                if let Some(function) = line.strip_prefix("function ") {
                    let name = function.split('(').next().unwrap_or_default();
                    class.members.insert(name.into(), Member { kind: None });
                } else if let Some((name, kind)) = line.split_once(": ")
                    && !line.starts_with('@')
                {
                    let name = name.trim_matches(['[', ']', '"']);
                    let kind = Some(readable(kind));
                    class.members.insert(name.into(), Member { kind });
                }
            }
        }
        Self(classes)
    }

    pub fn has(&self, class: &str) -> bool {
        self.0.contains_key(class)
    }

    /// The class itself and those it extends.
    fn line<'a>(&'a self, class: &str) -> impl Iterator<Item = (&'a str, &'a Class)> {
        let mut next = self.0.get_key_value(class);
        std::iter::from_fn(move || {
            let (name, class) = next?;
            next = (class.parent.as_ref()).and_then(|parent| self.0.get_key_value(parent));
            Some((name.as_str(), class))
        })
    }

    /// The class that brings a member, and the member's type if it isn't a function.
    pub fn owner(&self, class: &str, member: &str) -> Option<(&str, Option<&str>)> {
        self.line(class).find_map(|(name, class)| {
            let member = class.members.get(member)?;
            Some((name, member.kind.as_deref()))
        })
    }

    /// The class with these members: the biggest one that has nothing else.
    pub fn with_members(&self, names: &HashSet<&str>, only_functions: bool) -> Option<&str> {
        let count = |class: &Class| {
            let mut count = 0;
            for (name, member) in &class.members {
                if name.starts_with("__") || only_functions && member.kind.is_some() {
                    continue;
                }
                if !names.contains(name.as_str()) {
                    return None;
                }
                count += 1;
            }
            Some(count)
        };
        let all =
            |name: &str| -> Option<usize> { self.line(name).map(|(_, class)| count(class)).sum() };
        self.0
            .keys()
            .filter_map(|name| Some((all(name)?, name)))
            .filter(|(count, _): &(usize, _)| *count > 0)
            .max()
            .map(|(_, name)| name.as_str())
    }
}

/// `EnumMaterial` is how the rules write `Enum.Material`.
fn readable(kind: &str) -> String {
    match kind.strip_prefix("Enum") {
        Some(name) if name.starts_with(|first: char| first.is_ascii_uppercase()) => {
            format!("Enum.{name}")
        }
        _ => kind.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners() {
        let classes = &*CLASSES;
        assert_eq!(
            classes.owner("Part", "Anchored"),
            Some(("BasePart", Some("boolean")))
        );
        assert_eq!(
            classes.owner("Part", "Material"),
            Some(("BasePart", Some("Enum.Material")))
        );
        assert_eq!(classes.owner("Part", "Clone"), Some(("Instance", None)));
        assert_eq!(classes.owner("Part", "Nope"), None);
        for class in [
            "Part",
            "Players",
            "Humanoid",
            "Workspace",
            "Camera",
            "CFrame",
        ] {
            for only_functions in [false, true] {
                let names: HashSet<&str> = (classes.line(class))
                    .flat_map(|(_, class)| &class.members)
                    .filter(|(_, member)| !only_functions || member.kind.is_none())
                    .map(|(name, _)| name.as_str())
                    .collect();
                let found = classes.with_members(&names, only_functions).unwrap();
                // Another class may have the same ones, but nothing else.
                for name in names {
                    assert_eq!(
                        classes.owner(found, name).map(|(owner, _)| owner),
                        classes.owner(class, name).map(|(owner, _)| owner),
                        "{class}.{name}, found {found}"
                    );
                }
            }
        }
    }
}
