//! The content of one version of an item, and how two versions made at the same time are merged.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ids::Digest;
use crate::op::Kind;

/// How a version came to be. Shown with every item, so a person can see who said what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    /// The person wrote it in the app, in a terminal or in the brain folder.
    Person,
    /// An agent saved it.
    #[default]
    Agent,
    /// It was read from an agent's own files.
    Import,
    /// Somebody changed a file in the brain folder.
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Author {
    pub how: How,
    /// Agent id, such as `claude-code`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The agent's chat, so that everything from one chat can be undone together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl Author {
    pub fn person() -> Self {
        Self {
            how: How::Person,
            agent: None,
            session: None,
        }
    }

    pub fn agent(agent: &str, session: Option<&str>) -> Self {
        Self {
            how: How::Agent,
            agent: Some(agent.to_owned()),
            session: session.map(str::to_owned),
        }
    }

    pub fn import(agent: &str) -> Self {
        Self {
            how: How::Import,
            agent: Some(agent.to_owned()),
            session: None,
        }
    }
}

/// A file that belongs to a skill or a customization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    pub blob: Digest,
    pub size: u64,
}

/// The content of one version.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Body {
    pub space: String,
    /// Title of a fact, name of a skill, and so on.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tags: BTreeSet<String>,
    /// Relative path to content, for skills and customizations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, FileRef>,
    /// Further values that depend on the kind, such as the state of a task.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    pub by: Author,
    /// When the item was first made, in milliseconds since 1970.
    pub created: i64,
    /// There were hidden characters in the text before it was saved. The person should know that
    /// when they decide about it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Body {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }

    pub fn set_field(&mut self, name: &str, value: Option<&str>) {
        match value {
            Some(value) => self.fields.insert(name.to_owned(), value.to_owned()),
            None => self.fields.remove(name),
        };
    }

    /// Whether two versions say the same, no matter who wrote them.
    pub fn same_content(&self, other: &Self) -> bool {
        self.space == other.space
            && self.name == other.name
            && self.text == other.text
            && self.tags == other.tags
            && self.files == other.files
            && self.fields == other.fields
    }
}

/// Names of the fields that say who works on a task. They always change together.
const CLAIM: [&str; 4] = ["state", "claimed-by", "claimed-at", "claimed-until"];

/// Take the side that changed. `None` if both changed in different ways.
fn pick<'a, T: PartialEq + ?Sized>(base: &'a T, a: &'a T, b: &'a T) -> Option<&'a T> {
    if a == b || b == base {
        Some(a)
    } else if a == base {
        Some(b)
    } else {
        None
    }
}

/// Three-way merge of maps, entry by entry. Returns whether everything fitted together.
/// Where it did not, side `b` is used.
fn merge_map<V: Clone + PartialEq>(
    base: &BTreeMap<String, V>,
    a: &BTreeMap<String, V>,
    b: &BTreeMap<String, V>,
) -> (BTreeMap<String, V>, bool) {
    let mut clean = true;
    let mut out = BTreeMap::new();
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    for key in keys {
        let (base, a, b) = (base.get(key), a.get(key), b.get(key));
        let value = pick(&base, &a, &b).copied().unwrap_or_else(|| {
            clean = false;
            b.or(a)
        });
        if let Some(value) = value {
            out.insert(key.clone(), value.clone());
        }
    }
    (out, clean)
}

/// Merge two versions that were made at the same time from the same earlier version.
///
/// The result does not depend on the device, only on the arguments. `b` must be the later one.
/// The second value is false if both sides changed the same thing in different ways. Then the
/// result has `b`'s side, and the person should look at it.
pub fn merge(kind: Kind, base: &Body, a: &Body, b: &Body) -> (Body, bool) {
    let mut clean = true;
    let mut text_of = |base: &String, a: &String, b: &String| {
        pick(base, a, b).cloned().unwrap_or_else(|| {
            clean = false;
            b.clone()
        })
    };
    let space = text_of(&base.space, &a.space, &b.space);
    let name = text_of(&base.name, &a.name, &b.name);
    let text = match pick(&base.text, &a.text, &b.text) {
        Some(text) => text.clone(),
        None => diffy::merge(&base.text, &a.text, &b.text).unwrap_or_else(|_| {
            clean = false;
            b.text.clone()
        }),
    };
    // A tag stays if both have it, or if one side added it.
    let tags = a
        .tags
        .union(&b.tags)
        .filter(|t| (a.tags.contains(*t) && b.tags.contains(*t)) || !base.tags.contains(*t))
        .cloned()
        .collect();
    let (files, files_clean) = merge_map(&base.files, &a.files, &b.files);
    let (mut fields, mut fields_clean) = merge_map(&base.fields, &a.fields, &b.fields);
    if kind == Kind::Task {
        let claim = |body: &Body| CLAIM.map(|name| body.field(name).map(str::to_owned));
        if claim(a) != claim(b) {
            let winner = earlier_claim(a, b);
            for name in CLAIM {
                match winner.field(name) {
                    Some(value) => fields.insert(name.to_owned(), value.to_owned()),
                    None => fields.remove(name),
                };
            }
            let rest = |body: &Body| {
                let mut fields = body.fields.clone();
                fields.retain(|name, _| !CLAIM.contains(&name.as_str()));
                fields
            };
            fields_clean = merge_map(&rest(base), &rest(a), &rest(b)).1;
        }
    }
    let merged = Body {
        space,
        name,
        text,
        tags,
        files,
        fields,
        by: b.by.clone(),
        created: a.created.min(b.created),
        hidden: a.hidden || b.hidden,
    };
    (merged, clean && files_clean && fields_clean)
}

/// Which side decides who works on a task: a finished task stays finished, and between two
/// claims the earlier one wins.
fn earlier_claim<'a>(a: &'a Body, b: &'a Body) -> &'a Body {
    let rank = |body: &Body| {
        let state = match body.field("state") {
            Some("done" | "cancelled") => 0,
            Some("claimed") => 1,
            _ => 2,
        };
        let at = body
            .field("claimed-at")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(i64::MAX);
        (state, at, body.field("claimed-by").unwrap_or("").to_owned())
    };
    if rank(a) <= rank(b) { a } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(text: &str) -> Body {
        Body {
            space: "personal".into(),
            name: "n".into(),
            text: text.into(),
            ..Body::default()
        }
    }

    #[test]
    fn different_lines_merge() {
        let base = body("one\ntwo\nthree\nfour\nfive\n");
        let a = body("ONE\ntwo\nthree\nfour\nfive\n");
        let mut b = body("one\ntwo\nthree\nfour\nFIVE\n");
        b.name = "new title".into();
        let (merged, clean) = merge(Kind::Fact, &base, &a, &b);
        assert!(clean);
        assert_eq!(merged.text, "ONE\ntwo\nthree\nfour\nFIVE\n");
        assert_eq!(merged.name, "new title");
    }

    #[test]
    fn same_line_is_a_conflict_and_the_later_side_shows() {
        let (merged, clean) = merge(Kind::Fact, &body("x"), &body("a"), &body("b"));
        assert!(!clean);
        assert_eq!(merged.text, "b");
        let (merged, clean) = merge(Kind::Fact, &body("x"), &body("y"), &body("y"));
        assert!(clean);
        assert_eq!(merged.text, "y");
    }

    #[test]
    fn tags_and_fields() {
        let tags = |list: &[&str]| list.iter().map(|t| t.to_string()).collect::<BTreeSet<_>>();
        let (mut base, mut a, mut b) = (body(""), body(""), body(""));
        base.tags = tags(&["old", "keep"]);
        a.tags = tags(&["keep", "from-a"]);
        b.tags = tags(&["old", "keep", "from-b"]);
        base.set_field("pin", Some("no"));
        a.set_field("pin", Some("yes"));
        b.set_field("pin", Some("no"));
        b.set_field("color", Some("red"));
        let (merged, clean) = merge(Kind::Fact, &base, &a, &b);
        assert!(clean);
        assert_eq!(merged.tags, tags(&["keep", "from-a", "from-b"]));
        assert_eq!(merged.field("pin"), Some("yes"));
        assert_eq!(merged.field("color"), Some("red"));
    }

    #[test]
    fn the_earlier_claim_wins_without_a_conflict() {
        let claimed = |who: &str, at: &str| {
            let mut task = body("do it");
            task.set_field("state", Some("claimed"));
            task.set_field("claimed-by", Some(who));
            task.set_field("claimed-at", Some(at));
            task.set_field("claimed-until", Some("999"));
            task
        };
        let base = body("do it");
        let (early, late) = (claimed("codex", "100"), claimed("hermes", "200"));
        for (a, b) in [(&early, &late), (&late, &early)] {
            let (merged, clean) = merge(Kind::Task, &base, a, b);
            assert!(clean);
            assert_eq!(merged.field("claimed-by"), Some("codex"));
            assert_eq!(merged.field("claimed-at"), Some("100"));
        }
        let mut done = body("do it");
        done.set_field("state", Some("done"));
        let (merged, clean) = merge(Kind::Task, &base, &early, &done);
        assert!(clean);
        assert_eq!(merged.field("state"), Some("done"));
        assert_eq!(merged.field("claimed-by"), None);
    }
}
