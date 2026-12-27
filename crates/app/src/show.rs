//! Shapes of answers that several functions use, and texts for people.

use std::collections::BTreeSet;
use std::time::Duration;

use mytopus_agents::{Source, Tool, Transport};
use mytopus_core::body::{Author, Body, How};
use mytopus_core::ids::DeviceId;
use mytopus_core::items::{View, What};
use mytopus_core::op::Kind;
use mytopus_core::spaces::ChatMode;
use mytopus_core::store::Store;
use serde::Serialize;
use similar::{ChangeTag, TextDiff};

use crate::Known;
use crate::brief::{SOURCE, SOURCE_NAME};
use crate::config::Config;

/// Letters of a preview.
const PREVIEW: usize = 200;
/// Lines around a change that are shown with it.
const AROUND: usize = 3;
/// Larger files are only named, not shown.
pub(crate) const MAX_SHOWN: usize = 400_000;
/// So many lines of one thing are shown at most.
pub(crate) const MAX_LINES: usize = 20_000;

/// Who did something, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct By {
    pub who: &'static str,
    pub agent: Option<String>,
    pub agent_name: Option<String>,
    pub session: Option<String>,
    pub computer: String,
}

/// Whose something is that came from an agent, if it is not simply the person's own.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ShownSource {
    pub kind: &'static str,
    /// The plugin, or the folder of the project.
    pub name: Option<String>,
}

impl ShownSource {
    pub fn of(source: &Source) -> Option<Self> {
        let (kind, name) = match source {
            Source::Own => return None,
            Source::Account => ("account", None),
            Source::Plugin(name) => ("plugin", Some(name.clone())),
            Source::Command => ("command", None),
            Source::Project(folder) => {
                let name = folder.file_name().unwrap_or(folder.as_os_str());
                ("project", Some(name.to_string_lossy().into_owned()))
            }
        };
        Some(Self { kind, name })
    }

    /// The same for something in the brain.
    pub fn of_body(body: &Body) -> Option<Self> {
        let kinds = ["account", "plugin", "command", "project"];
        let kind = body.field(SOURCE)?;
        Some(Self {
            kind: kinds.into_iter().find(|known| *known == kind)?,
            name: body.field(SOURCE_NAME).map(str::to_owned),
        })
    }
}

/// Something in the brain as a list shows it.
#[derive(Debug, Serialize)]
pub(crate) struct Item {
    pub id: String,
    pub kind: &'static str,
    pub area: String,
    pub title: String,
    pub preview: String,
    pub tags: BTreeSet<String>,
    pub at: i64,
    pub by: By,
    pub waiting: bool,
    pub conflict: bool,
    pub deleted: bool,
}

/// The changes of one file, or of one property such as the title.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FileDiff {
    pub file: Option<String>,
    pub lines: Vec<Line>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Line {
    pub t: &'static str,
    pub s: String,
}

pub(crate) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Fact => "fact",
        Kind::Instruction => "instruction",
        Kind::Skill => "skill",
        Kind::Tool => "tool",
        Kind::AgentFile => "agent-file",
        Kind::Task => "task",
        Kind::Handoff => "handoff",
        Kind::Space => "area",
        Kind::Unknown => "unknown",
    }
}

pub(crate) fn what_name(what: What) -> &'static str {
    match what {
        What::Created => "created",
        What::Changed => "changed",
        What::Deleted => "deleted",
    }
}

/// Looks up names for ids.
pub(crate) struct Show<'a> {
    pub store: &'a Store,
    pub config: &'a Config,
    pub known: &'a Known,
}

impl Show<'_> {
    pub fn agent(&self, id: &str) -> String {
        self.known.name(self.config, id)
    }

    pub fn computer(&self, id: &DeviceId) -> String {
        let membership = &self.store.state().membership;
        match membership.members.get(id) {
            Some(member) => member.name.clone(),
            None if membership.kits.contains_key(id) => "Recovery kit".into(),
            None => "Unknown computer".into(),
        }
    }

    pub fn by(&self, author: &Author, computer: &DeviceId) -> By {
        By {
            who: match author.how {
                How::Person => "person",
                How::Agent => "agent",
                How::Import => "import",
                How::Folder => "folder",
            },
            agent: author.agent.clone(),
            agent_name: author.agent.as_deref().map(|id| self.agent(id)),
            session: author.session.clone().filter(|s| !s.is_empty()),
            computer: self.computer(computer),
        }
    }

    pub fn item(&self, view: &View, deleted: bool) -> Item {
        let item = self.store.state().items.get(&view.id);
        Item {
            id: view.id.to_string(),
            kind: kind_name(view.kind),
            area: view.body.space.clone(),
            title: view.body.name.clone(),
            preview: preview(view.kind, &view.body.text),
            tags: view.body.tags.clone(),
            at: view.at,
            by: self.by(&view.body.by, &view.dev),
            waiting: item.is_some_and(|i| !i.waiting().is_empty()),
            conflict: !view.conflict.is_empty(),
            deleted,
        }
    }

    /// What changed between two contents of one thing.
    pub fn diff(&self, kind: Kind, before: Option<&Body>, after: Option<&Body>) -> Vec<FileDiff> {
        let mut room = MAX_LINES;
        self.diff_within(kind, before, after, &mut room).0
    }

    /// The same, but not more lines than there is room for. Also returns the names of files that
    /// were too long.
    pub fn diff_within(
        &self,
        kind: Kind,
        before: Option<&Body>,
        after: Option<&Body>,
        room: &mut usize,
    ) -> (Vec<FileDiff>, Vec<String>) {
        let mut too_long = Vec::new();
        let mut fit = |name: &str, old: Option<&[u8]>, new: Option<&[u8]>| {
            let count = |data: Option<&[u8]>| data.map_or(0, |d| d.split(|b| *b == b'\n').count());
            let is_shown = |data: Option<&[u8]>| data.is_none_or(|d| d.len() <= MAX_SHOWN);
            // A small change in a large file is shown, so this can only be said for new ones.
            let fits = is_shown(old) && is_shown(new) && (old.is_some() || count(new) <= *room);
            let mut lines = data_lines(old, new, if fits { MAX_SHOWN } else { 0 });
            if fits && lines.len() > *room {
                lines = data_lines(old, new, 0);
                too_long.push(name.to_owned());
            } else if !fits {
                too_long.push(name.to_owned());
            }
            *room = room.saturating_sub(lines.len());
            lines
        };
        let mut list = Vec::new();
        if let (None, Some(after)) = (before, after)
            && !after.tags.is_empty()
        {
            list.push(FileDiff {
                file: Some("Tags".into()),
                lines: lines("", &tags(after)),
            });
        }
        if let (Some(before), Some(after)) = (before, after) {
            let mut property = |name: &str, old: &str, new: &str| {
                if old != new {
                    list.push(FileDiff {
                        file: Some(name.into()),
                        lines: lines(old, new),
                    });
                }
            };
            property("Title", &before.name, &after.name);
            if kind != Kind::Space {
                property("Area", &before.space, &after.space);
            }
            property("Tags", &tags(before), &tags(after));
            if kind == Kind::Task {
                let state = |body: &Body| body.field("state").unwrap_or("open").to_owned();
                property("State", &state(before), &state(after));
            }
        }
        let text = |body: Option<&Body>| body.map(|b| shown_text(kind, b).into_bytes());
        let (old, new) = (text(before), text(after));
        let main = FileDiff {
            file: (kind == Kind::Skill).then(|| "SKILL.md".into()),
            lines: fit("SKILL.md", old.as_deref(), new.as_deref()),
        };
        let paths: BTreeSet<&String> = [before, after]
            .into_iter()
            .flatten()
            .flat_map(|body| body.files.keys())
            .collect();
        for path in paths {
            let old = before.and_then(|b| b.files.get(path));
            let new = after.and_then(|b| b.files.get(path));
            if old.map(|f| &f.blob) != new.map(|f| &f.blob) {
                let read = |file| self.store.file(file);
                let (old, new) = (old.and_then(read), new.and_then(read));
                list.push(FileDiff {
                    file: Some(path.clone()),
                    lines: fit(path, old.as_deref(), new.as_deref()),
                });
            }
        }
        if !main.lines.is_empty() || list.is_empty() {
            list.insert(0, main);
        }
        (list, too_long)
    }
}

fn tags(body: &Body) -> String {
    body.tags.iter().cloned().collect::<Vec<_>>().join(", ")
}

/// The text of something as a person can read it. Areas have settings instead of a text.
pub(crate) fn shown_text(kind: Kind, body: &Body) -> String {
    if kind != Kind::Space {
        return body.text.clone();
    }
    let names: Vec<&str> = body
        .fields
        .keys()
        .filter_map(|name| name.strip_prefix("agent:"))
        .collect();
    let agents = match (body.field("all-agents"), names.is_empty()) {
        (Some(_), _) => "All connected agents may use this area.".to_owned(),
        (None, true) => "No agent may use this area.".to_owned(),
        (None, false) => format!("These agents may use this area: {}.", names.join(", ")),
    };
    let chats = match body.field("chats") {
        Some(text) if text == ChatMode::Full.as_str() => "Chats are saved completely.",
        Some(text) if text == ChatMode::Summaries.as_str() => {
            "Of each chat, the first request and the last answer are saved."
        }
        _ => "Chats are not saved.",
    };
    format!("{agents}\n{chats}")
}

/// Cut a text to a number of letters, in one line.
pub(crate) fn short(text: &str, letters: usize) -> String {
    // Don't look at a whole book for a few words.
    let line = text
        .split_whitespace()
        .take(letters)
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() <= letters {
        return line;
    }
    let cut: String = line.chars().take(letters - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The first words that say something to a person.
pub(crate) fn preview(kind: Kind, text: &str) -> String {
    match kind {
        Kind::Skill => short(&skill_words(text), PREVIEW),
        Kind::Tool => {
            let tool = serde_json::from_str::<Tool>(text);
            short(
                &tool.map_or_else(|_| text.into(), |t| where_to(&t)),
                PREVIEW,
            )
        }
        _ => short(text, PREVIEW),
    }
}

/// What a tool connection starts or connects to.
pub(crate) fn where_to(tool: &Tool) -> String {
    match &tool.transport {
        Transport::Stdio { command, args, .. } => {
            let words = [command].into_iter().chain(args);
            words.cloned().collect::<Vec<_>>().join(" ")
        }
        Transport::Http { url, .. } => url.clone(),
    }
}

/// The description of a skill, or its first words if it has none.
fn skill_words(text: &str) -> String {
    let Some(rest) = text.trim_start().strip_prefix("---") else {
        return text.into();
    };
    let Some((head, body)) = rest.split_once("\n---") else {
        return text.into();
    };
    let mut lines = head.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(value) = line.strip_prefix("description:") else {
            continue;
        };
        // A long description can go on in the next, indented lines.
        let mut words = value
            .trim()
            .trim_matches(['"', '\'', '|', '>', '-'])
            .to_owned();
        while let Some(more) = lines.next_if(|l| l.starts_with([' ', '\t'])) {
            words.push(' ');
            words.push_str(more.trim());
        }
        if !words.trim().is_empty() {
            return words;
        }
    }
    body.into()
}

fn line(t: &'static str, s: impl Into<String>) -> Line {
    Line { t, s: s.into() }
}

/// The lines that differ, with a few around them.
pub(crate) fn lines(before: &str, after: &str) -> Vec<Line> {
    if before == after {
        return Vec::new();
    }
    // A last line that only got a line end would look like two lines that are the same.
    let ended = |text: &str| match text.is_empty() || text.ends_with('\n') {
        true => text.to_owned(),
        false => format!("{text}\n"),
    };
    let (old, new) = (ended(before), ended(after));
    let (old, new) = match old == new {
        true => (before, after),
        false => (old.as_str(), new.as_str()),
    };
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(400))
        .diff_lines(old, new);
    let mut result = Vec::new();
    let mut shown_until = 0;
    for group in diff.grouped_ops(AROUND) {
        let start = group.first().map_or(0, |op| op.old_range().start);
        if start > shown_until {
            result.push(line("…", ""));
        }
        for op in &group {
            for change in diff.iter_changes(op) {
                let t = match change.tag() {
                    ChangeTag::Equal => " ",
                    ChangeTag::Delete => "-",
                    ChangeTag::Insert => "+",
                };
                let text: &str = change.value();
                result.push(line(t, text.trim_end_matches(['\n', '\r'])));
            }
            shown_until = op.old_range().end;
        }
    }
    if shown_until < diff.old_len() {
        result.push(line("…", ""));
    }
    result
}

/// The same for files, which may be something else than text. Files with more than `max` bytes are
/// only named.
pub(crate) fn data_lines(before: Option<&[u8]>, after: Option<&[u8]>, max: usize) -> Vec<Line> {
    fn text(data: Option<&[u8]>, max: usize) -> Option<&str> {
        match data {
            None => Some(""),
            Some(data) if data.len() > max => None,
            Some(data) => std::str::from_utf8(data).ok().filter(|t| !t.contains('\0')),
        }
    }
    match (text(before, max), text(after, max)) {
        (Some(before), Some(after)) => lines(before, after),
        _ => {
            let size = |t, data: Option<&[u8]>| {
                data.map(|data| line(t, format!("({} bytes, can't be shown)", data.len())))
            };
            [size("-", before), size("+", after)]
                .into_iter()
                .flatten()
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| format!("{}{}", l.t, l.s)).collect()
    }

    #[test]
    fn only_what_differs_is_shown() {
        let old: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        let new = old.replace("line 10\n", "line ten\n");
        let shown = flat(&lines(&old, &new));
        assert_eq!(
            shown,
            [
                "…",
                " line 7",
                " line 8",
                " line 9",
                "-line 10",
                "+line ten",
                " line 11",
                " line 12",
                " line 13",
                "…"
            ]
        );
        assert!(lines("same", "same").is_empty());
        for (old, new) in [("a\nb\n", "c\nb"), ("a\nb", "c\nb\n")] {
            assert_eq!(flat(&lines(old, new)), ["-a", "+c", " b"]);
        }
        // If nothing else differs, that has to be seen.
        assert_eq!(flat(&lines("a\n", "a")), ["-a", "+a"]);
        assert_eq!(flat(&lines("", "a\r\nb")), ["+a", "+b"]);
        assert_eq!(flat(&lines("a\n", "")), ["-a"]);
    }

    #[test]
    fn files_that_are_not_text_are_only_named() {
        let shown = flat(&data_lines(Some(&[0, 1, 2]), Some(b"text"), 10));
        assert_eq!(
            shown,
            ["-(3 bytes, can't be shown)", "+(4 bytes, can't be shown)"]
        );
        assert_eq!(flat(&data_lines(None, Some(b"text"), 10)), ["+text"]);
    }

    #[test]
    fn previews() {
        let skill = "---\nname: pdf\ndescription: >\n  Reads PDF\n  files.\nother: x\n---\n# PDF";
        assert_eq!(preview(Kind::Skill, skill).trim(), "Reads PDF files.");
        assert_eq!(preview(Kind::Skill, "# Just text"), "# Just text");
        assert_eq!(preview(Kind::Skill, "---\nname: x\n---\nDo it."), "Do it.");
        let tool = r#"{"name":"x","type":"stdio","command":"npx","args":["-y","x"]}"#;
        assert_eq!(preview(Kind::Tool, tool), "npx -y x");
        assert_eq!(short("a  b\n c", 10), "a b c");
        assert_eq!(short("ääääää", 4), "äää…");
    }
}
