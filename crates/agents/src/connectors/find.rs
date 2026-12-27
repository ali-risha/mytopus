//! What an agent already has: its memories, the person's instructions, skills, tool connections
//! and customizations. Whatever can't be read is left out, so that the rest still arrives. Nothing
//! that Mytopus wrote is in it, unless the person changed it afterwards.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mytopus_core::blobs::MAX_BLOB;
use mytopus_core::items::{MAX_FILES, MAX_FILES_TOTAL, MAX_TEXT};
use mytopus_core::names::check_rel_path;
use serde_json::Value;

use super::agent::Agent;
use super::commands::{as_skill, commands};
use super::copies::LARGEST_EXTRA;
use super::edit::{LARGEST_FILE, Node, Settings, Step, decode, markdown};
use super::files::{self, hash};
use super::folders::{matching, name_from, setting, skill_files, split};
use super::logins::read_tool;
use super::shared::Shared;
use super::skills::is_one_of;
use super::tools::{Tools, holds, is_mytopus};
use crate::{Found, FoundItem, Machine, Record, Skill, Source};

const MOST_NOTES: usize = 5_000;
/// Longest title, in characters.
const LONGEST_TITLE: usize = 80;

/// Something that an agent has remembered on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    pub origin: PathBuf,
    pub title: String,
    pub text: String,
}

impl Note {
    /// `about` says in one line what it is. If it is empty, the first line of the text does.
    pub fn new(origin: &Path, about: &str, text: &str) -> Self {
        let about = first_line(about).or_else(|| first_line(text));
        let about = about.unwrap_or_default();
        let text = text.trim();
        let title = shorten(&about, LONGEST_TITLE);
        // What did not fit into the title must not get lost.
        let is_lost = title != about && first_line(text).as_ref() != Some(&about);
        Self {
            origin: origin.to_owned(),
            text: match text.is_empty() || is_lost {
                true => format!("{about}\n\n{text}").trim().to_owned(),
                false => text.to_owned(),
            },
            title,
        }
    }
}

/// The first line that says something, without the signs of Markdown around it.
pub(crate) fn first_line(text: &str) -> Option<String> {
    let signs = ['#', '-', '*', '>', '_', ' ', '\t'];
    let lines = text
        .lines()
        .map(|line| line.replace(['`'], "").replace("**", ""));
    let mut lines = lines.map(|line| line.trim_matches(signs).to_owned());
    lines.find(|line| !line.is_empty())
}

/// Cuts a long line after a whole word. `longest` is the number of characters.
pub(crate) fn shorten(line: &str, longest: usize) -> String {
    if line.chars().count() <= longest {
        return line.to_owned();
    }
    let cut: String = line.chars().take(longest).collect();
    let words = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(words, _)| words);
    format!("{}…", words.trim_end_matches([',', '.', ':', ';', ' ']))
}

/// Splits a Markdown text into notes: one for each heading of the topmost level that has several.
pub(crate) fn sections(origin: &Path, text: &str) -> Vec<Note> {
    let mut in_code = false;
    let level_of = |line: &str| {
        in_code ^= line.trim_start().starts_with("```");
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        let is_heading = line.trim_start_matches('#').starts_with(' ') && level <= 6;
        if is_heading && !in_code { level } else { 0 }
    };
    let levels: Vec<usize> = text.lines().map(level_of).collect();
    let has_several = |level: &usize| levels.iter().filter(|other| *other == level).count() > 1;
    // A note under the only heading is the same note when others come below it later.
    let only = || {
        let mut filled = text.lines().zip(&levels);
        let (_, level) = filled.find(|(line, _)| !line.trim().is_empty())?;
        let has_text = filled.any(|(line, _)| !line.trim().is_empty());
        has_text.then_some(*level)
    };
    let split_at = (1..=6).find(has_several).or_else(only).unwrap_or(0);

    let mut parts = vec![("", Vec::new())];
    for (line, level) in text.lines().zip(&levels) {
        match parts.last_mut() {
            Some((_, lines)) if *level == 0 || *level > split_at => lines.push(line),
            _ => parts.push((line, Vec::new())),
        }
    }
    parts
        .into_iter()
        .map(|(heading, lines)| (heading, lines.join("\n")))
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(heading, text)| Note::new(origin, heading, &text))
        .collect()
}

/// Reads files with memories: one for each memory, with settings at its top that say what it is
/// about, or several under headings. A `MEMORY.md` can also be an index that names the others.
pub(crate) fn remembered(files: &[PathBuf]) -> Vec<Note> {
    let read = |path: &PathBuf| {
        let Some(text) = text(path) else {
            return Vec::new();
        };
        if path.file_name().is_some_and(|name| name == "MEMORY.md") {
            let folder = path.parent().unwrap_or(path);
            let names = files.iter().filter_map(|file| name_from(folder, file));
            return sections(path, &without_index(&text, &names.collect()));
        }
        let (settings, rest) = split(&text);
        let Some(settings) = settings else {
            return sections(path, &text);
        };
        let name = || setting(&settings, "name").map(|name| name.replace(['-', '_'], " "));
        let about = setting(&settings, "description").or_else(name);
        vec![Note::new(path, &about.unwrap_or_default(), rest)]
    };
    files.iter().flat_map(read).collect()
}

/// Leaves out the lines that only point to one of the other files.
fn without_index(text: &str, names: &BTreeSet<String>) -> String {
    let points = |line: &str| {
        let target = line
            .split_once("](")
            .and_then(|(_, rest)| rest.split_once(')'));
        target.is_some_and(|(name, _)| names.contains(name.trim_start_matches("./")))
    };
    let lines: Vec<&str> = text.lines().filter(|line| !points(line)).collect();
    lines.join("\n")
}

/// The content of a file, if it is a real one and not too large.
pub(crate) fn content(path: &Path, largest: usize) -> Option<Vec<u8>> {
    let size = files::look(path).ok()??.len();
    if size > largest as u64 {
        return None;
    }
    files::read(path).ok()?
}

/// The same for a file that holds text.
pub(crate) fn text(path: &Path) -> Option<String> {
    let data = content(path, LARGEST_EXTRA)?;
    decode(&data).ok().map(|(_, text)| text.to_owned())
}

/// The person's own text in a file with instructions, without the Mytopus part.
pub(crate) fn instructions(path: &Path) -> Option<String> {
    plain(&text(path)?)
}

pub(crate) fn plain(text: &str) -> Option<String> {
    filled(&markdown::without(text).ok()?)
}

/// The same for a rule in a file of its own, if it always counts.
pub(crate) fn rule(path: &Path) -> Option<String> {
    general(&text(path)?)
}

pub(crate) fn general(text: &str) -> Option<String> {
    let (settings, rest) = split(text);
    if settings.is_some_and(|settings| !is_general(&settings)) {
        return None;
    }
    filled(&markdown::without(rest).ok()?)
}

/// The SHA-256 of all files that Mytopus wrote.
pub(crate) type Ours = BTreeMap<PathBuf, String>;

fn is_ours(ours: &Ours, path: &Path, data: &[u8]) -> bool {
    ours.get(path).is_some_and(|old| *old == hash(data))
}

/// Reads one skill. A part of it would look like all of it, so if a file can't be read, the whole
/// skill is left out. So is one that Mytopus wrote.
pub(crate) fn read_skill(folder: &Path, ours: &Ours) -> Option<Skill> {
    let name = folder.file_name()?.to_str()?.to_owned();
    let paths = skill_files(folder);
    if paths.len() > MAX_FILES {
        return None;
    }
    let mut files = BTreeMap::new();
    let mut size = 0;
    let mut all_ours = true;
    for (file, path) in paths {
        check_rel_path(&format!("{name}/{file}")).ok()?;
        let data = content(&path, MAX_BLOB)?;
        size += data.len();
        if size > MAX_FILES_TOTAL {
            return None;
        }
        all_ours &= is_ours(ours, &path, &data);
        files.insert(file, data);
    }
    (!all_ours).then_some(Skill { name, files })
}

/// `folder` is the agent's settings folder.
pub(crate) fn find(
    agent: &'static Agent,
    machine: &Machine,
    folder: &Path,
    last: &Record,
) -> Vec<Found> {
    let mut ours = last.files.clone();
    if let Ok(shared) = Shared::open(machine) {
        ours.extend(shared.files());
    }
    let mut search = Search {
        agent,
        machine,
        last,
        folder: folder.to_owned(),
        ours,
        found: Vec::new(),
    };
    search.instructions();
    search.rules();
    search.memories();
    search.skills();
    search.tools();
    search.extras();
    search.commands();
    search.found
}

struct Search<'a> {
    agent: &'static Agent,
    machine: &'a Machine,
    last: &'a Record,
    folder: PathBuf,
    ours: Ours,
    found: Vec<Found>,
}

impl Search<'_> {
    fn push(&mut self, origin: &Path, what: FoundItem) {
        self.found.push(Found {
            origin: origin.to_owned(),
            from: Source::Own,
            what,
        });
    }

    fn is_ours(&self, path: &Path, data: &[u8]) -> bool {
        is_ours(&self.ours, path, data)
    }

    /// All files that fit the patterns, under names that work on every computer.
    fn files(&self, patterns: &[&str]) -> BTreeMap<String, PathBuf> {
        let found = patterns
            .iter()
            .flat_map(|pattern| matching(&self.folder, pattern));
        found
            .filter(|(name, _)| check_rel_path(name).is_ok())
            .collect()
    }

    fn instructions(&mut self) {
        let Some(table) = &self.agent.text else {
            return;
        };
        let names = table.files.iter();
        let mut paths: Vec<PathBuf> = names.map(|name| self.folder.join(name)).collect();
        paths.extend((table.others)(self.machine, &self.folder));
        for path in paths {
            // The form of GitHub Copilot, with settings that say for which files it counts.
            let is_rule = path.to_string_lossy().ends_with(".instructions.md");
            let text = if is_rule {
                rule(&path)
            } else {
                instructions(&path)
            };
            if let Some(text) = text {
                self.push(&path, FoundItem::Instructions { text });
            }
        }
    }

    /// Rules in files of their own. One that only counts for some files or on demand would be
    /// wrong as a general instruction, so it stays a file for this agent.
    fn rules(&mut self) {
        for (name, path) in self.files(self.agent.rules) {
            let Some(data) = content(&path, LARGEST_EXTRA) else {
                continue;
            };
            let Ok((_, text)) = decode(&data) else {
                continue;
            };
            if self.is_ours(&path, &data) {
                continue;
            }
            let (settings, rest) = split(text);
            if settings.is_some_and(|settings| !is_general(&settings)) {
                self.push(&path, FoundItem::File { name, data });
            } else if let Some(text) = filled(rest) {
                self.push(&path, FoundItem::Instructions { text });
            }
        }
    }

    fn memories(&mut self) {
        let notes = (self.agent.memories)(&self.folder, self.machine);
        for note in notes.into_iter().take(MOST_NOTES) {
            if let Some(text) = filled(&note.text) {
                let title = note.title;
                self.push(&note.origin, FoundItem::Fact { title, text });
            }
        }
    }

    /// The skills in the folders of the agent and in the shared one, those of the account and those
    /// of plugins. Those in the folder of another agent are found there.
    fn skills(&mut self) {
        let Some(table) = &self.agent.skills else {
            return;
        };
        let built_in = table.built_in(&self.folder);
        for (path, from) in table.all(self.machine, &self.folder, false) {
            if from == Source::Own && is_one_of(&path, &built_in) {
                continue;
            }
            if let Some(skill) = read_skill(&path, &self.ours) {
                self.found.push(Found {
                    origin: path,
                    from,
                    what: FoundItem::Skill(skill),
                });
            }
        }
    }

    fn tools(&mut self) {
        let Some(table) = &self.agent.tools else {
            return;
        };
        for path in (table.files)(self.machine, &self.folder) {
            let entries = self.entries(table, &path).unwrap_or_default();
            for (name, entry) in entries {
                let what = read_tool(&name, &entry).map(FoundItem::Tool);
                if let Some(what) = what
                    && !self.found.iter().any(|found| found.what == what)
                {
                    self.push(&path, what);
                }
            }
        }
    }

    /// The tool connections in a file that are in use and not ours.
    fn entries(&self, table: &Tools, path: &Path) -> Option<Vec<(String, Value)>> {
        let data = content(path, LARGEST_FILE)?;
        let settings = Settings::open(table.format, Some(&data), &[]).ok()?;
        let entries = table.listing.entries(&settings).ok()?.into_iter();
        let written = self.last.entries.get(path);
        let is_ours = |name: &str, entry: &Value| {
            let old = written.and_then(|written| written.get(name));
            is_mytopus(entry) || old.is_some_and(|old| holds(entry, old))
        };
        let entries = entries.map(|(name, _, entry)| (name, entry));
        Some(
            entries
                .filter(|(name, entry)| !is_off(entry) && !is_ours(name, entry))
                .collect(),
        )
    }

    fn extras(&mut self) {
        for (name, path) in self.files(self.agent.extras) {
            if let Some(data) = content(&path, LARGEST_EXTRA)
                && !self.is_ours(&path, &data)
            {
                self.push(&path, FoundItem::File { name, data });
            }
        }
    }

    /// Commands, as skills that other agents understand.
    fn commands(&mut self) {
        for (path, name) in commands(&self.folder, self.agent.commands) {
            if let Some(data) = content(&path, LARGEST_EXTRA)
                && !self.is_ours(&path, &data)
                && let Some(skill) = as_skill(&name, &data)
            {
                self.found.push(Found {
                    origin: path,
                    from: Source::Command,
                    what: FoundItem::Skill(skill),
                });
            }
        }
    }
}

/// Whether the person has switched a tool off.
fn is_off(entry: &Value) -> bool {
    entry.get("enabled") == Some(&Value::Bool(false))
        || entry.get("disabled") == Some(&Value::Bool(true))
}

/// Whether a rule counts always and everywhere, as far as the settings at its top say.
fn is_general(settings: &Node) -> bool {
    let is_for_all = |key: &str| {
        let value = settings.get(&[Step::Key(key)]).ok().flatten();
        value.is_none_or(|value| {
            value.is_empty() || matches!(value.value().as_str(), Some("**" | "**/*" | "*"))
        })
    };
    ["paths", "globs", "applyTo"].into_iter().all(is_for_all)
        && setting(settings, "trigger").is_none_or(|trigger| trigger == "always_on")
        && setting(settings, "alwaysApply").is_none_or(|always| always != "false")
}

/// The text without empty lines around it, cut to the size that one item can have.
fn filled(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text.get(..text.floor_char_boundary(MAX_TEXT))?;
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(about: &str, text: &str) -> (String, String) {
        let note = Note::new(Path::new("/a"), about, text);
        (note.title, note.text)
    }

    #[test]
    fn titles_are_short_and_nothing_gets_lost() {
        for (about, text, title, whole) in [
            ("## Tea **and** `x`", "\ngreen\n", "Tea and x", "green"),
            (
                "",
                "- likes *tea*\n- a lot",
                "likes *tea",
                "- likes *tea*\n- a lot",
            ),
            ("prefers tea", "", "prefers tea", "prefers tea"),
            ("", "", "", ""),
        ] {
            assert_eq!(note(about, text), (title.to_owned(), whole.to_owned()));
        }
        let long = "word, ".repeat(40);
        let (title, text) = note(&long, "x");
        assert!(title.chars().count() <= LONGEST_TITLE + 1);
        assert!(title.ends_with("word…"));
        assert_eq!(text, format!("{}\n\nx", long.trim()));
        let (title, text) = note("", &long);
        assert!(title.ends_with("word…"));
        assert_eq!(text, long.trim());
        let (title, _) = note(&"語".repeat(200), "x");
        assert_eq!(title.chars().count(), LONGEST_TITLE + 1);
    }

    #[test]
    fn splits_at_the_topmost_level_that_has_several_headings() {
        let split = |text: &str| -> Vec<(String, String)> {
            let notes = sections(Path::new("/a"), text).into_iter();
            notes.map(|note| (note.title, note.text)).collect()
        };
        let own = |notes: &[(&str, &str)]| -> Vec<(String, String)> {
            let notes = notes.iter();
            notes
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect()
        };
        let text = "# All\nabout\n## Tea\n- green\n### Cup\n```sh\n## no heading\n```\n## Empty\n\n\
                    ## Milk\n#no heading";
        assert_eq!(
            split(text),
            own(&[
                ("All", "about"),
                ("Tea", "- green\n### Cup\n```sh\n## no heading\n```"),
                ("Milk", "#no heading"),
            ])
        );
        assert_eq!(
            split("# A\n1\n# B\n## C\n2"),
            own(&[("A", "1"), ("B", "## C\n2")])
        );
        assert_eq!(split("# A\nx\n## B\ny"), own(&[("A", "x\n## B\ny")]));
        assert_eq!(split("# A\nx"), own(&[("A", "x")]));
        assert_eq!(split("# A\n"), own(&[("A", "# A")]));
        assert_eq!(split("x\n# A\ny"), own(&[("x", "x\n# A\ny")]));
        assert_eq!(split("just text"), own(&[("just text", "just text")]));
        assert_eq!(split("\n \n"), own(&[]));
    }

    #[test]
    fn rules_with_conditions_are_not_general() {
        for (top, general) in [
            ("a: 1", true),
            ("paths:", true),
            ("applyTo: \"**\"", true),
            ("applyTo: '**/*.ts'", false),
            ("paths:\n  - src/**", false),
            ("globs: src/**", false),
            ("trigger: always_on", true),
            ("trigger: manual", false),
            ("alwaysApply: false", false),
            ("alwaysApply: true", true),
        ] {
            let text = format!("---\n{top}\n---\nBody");
            let (settings, _) = split(&text);
            assert_eq!(is_general(&settings.unwrap()), general, "{top}");
        }
    }
}
