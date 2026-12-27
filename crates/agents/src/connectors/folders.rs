//! Looking through folders: patterns for file names, and skill folders.

use std::collections::VecDeque;
use std::fs::{self, DirEntry, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use mytopus_core::names::MAX_PATH_LEVELS as DEEPEST;

use super::edit::{Node, Step, What, decode, yaml};

/// How much one search looks at. It keeps a huge folder from stopping everything.
#[derive(Clone, Copy)]
struct Most {
    /// Entries in a single folder.
    in_one: usize,
    /// Entries in all folders together.
    entries: usize,
    /// Folders that are opened.
    folders: usize,
}

const MOST: Most = Most {
    in_one: 20_000,
    entries: 100_000,
    folders: 5_000,
};
/// The settings at the top of a skill are always near its start.
const TOP_OF_FILE: u64 = 64 * 1024;

/// Whether a name with forward slashes fits a pattern. `*` stands for any part of one name, and
/// `**` for any number of folders: `agents/**/*.md` is each `.md` file somewhere in `agents`.
pub(crate) fn fits(pattern: &str, name: &str) -> bool {
    fn parts_fit(pattern: &[&str], name: &[&str]) -> bool {
        match (pattern.split_first(), name.split_first()) {
            (None, None) => true,
            (Some((&"**", rest)), None) => parts_fit(rest, name),
            (Some((&"**", rest)), Some((_, more))) => {
                parts_fit(rest, name) || parts_fit(pattern, more)
            }
            (Some((word, rest)), Some((part, more))) => {
                word_fits(word, part) && parts_fit(rest, more)
            }
            _ => false,
        }
    }
    let pattern: Vec<&str> = pattern.split('/').collect();
    let name: Vec<&str> = name.split('/').collect();
    name.len() <= DEEPEST && parts_fit(&pattern, &name)
}

fn word_fits(word: &str, part: &str) -> bool {
    match word.split_once('*') {
        None => word == part,
        Some((start, end)) => {
            part.len() > start.len() + end.len()
                && part.starts_with(start)
                && part.ends_with(end)
                && !part.starts_with('.')
        }
    }
}

/// All files in `folder` that fit a pattern, with their names from there on. Skips links and
/// whatever can't be read.
pub(crate) fn matching(folder: &Path, pattern: &str) -> Vec<(String, PathBuf)> {
    // Only the part of the folder that the pattern is about, because some folders are huge.
    let words: Vec<&str> = pattern.split('/').collect();
    let fixed = fixed_words(pattern);
    let start = words
        .iter()
        .take(fixed)
        .fold(folder.to_owned(), |path, word| path.join(word));
    if !is_real(&start, folder) {
        return Vec::new();
    }
    if fixed == words.len() {
        let is_file = fs::symlink_metadata(&start).is_ok_and(|found| found.is_file());
        return is_file
            .then(|| (pattern.to_owned(), start))
            .into_iter()
            .collect();
    }
    let depth = match words.contains(&"**") {
        true => DEEPEST,
        false => words.len() - fixed,
    };
    Walk::to(depth)
        .through(&start)
        .into_iter()
        .filter(|entry| entry.is_file)
        .filter_map(|entry| Some((name_from(folder, &entry.path)?, entry.path)))
        .filter(|(name, _)| fits(pattern, name))
        .collect()
}

/// How many names a pattern starts with that stand for themselves: one for `agents/**/*.md`.
fn fixed_words(pattern: &str) -> usize {
    let words = pattern.split('/');
    words.take_while(|word| !word.contains('*')).count()
}

/// The part of a name that a pattern leaves open: `team/a.md` for `agents/**/*.md` and
/// `agents/team/a.md`.
pub(crate) fn open_part<'a>(pattern: &str, name: &'a str) -> &'a str {
    let open = name.splitn(fixed_words(pattern) + 1, '/').last();
    open.unwrap_or(name)
}

/// All folders in `folder` that fit a pattern such as `plugins/*`, without links on the way.
pub(crate) fn folders_like(folder: &Path, pattern: &str) -> Vec<PathBuf> {
    let next = |found: Vec<PathBuf>, word: &str| -> Vec<PathBuf> {
        let found = found.into_iter();
        match word {
            "*" => found
                .flat_map(|folder| inside(&folder))
                .take(MOST.folders)
                .collect(),
            name => found
                .map(|folder| folder.join(name))
                .filter(|folder| is_folder(folder))
                .collect(),
        }
    };
    pattern.split('/').fold(vec![folder.to_owned()], next)
}

/// Whether something is there and no link is on the way to it from `folder`.
pub(crate) fn is_real(path: &Path, folder: &Path) -> bool {
    path.ancestors()
        .take_while(|part| *part != folder)
        .all(|part| fs::symlink_metadata(part).is_ok_and(|found| !found.is_symlink()))
}

/// Whether this is a folder and not a link to one.
pub(crate) fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_dir())
}

/// The name of a file from `folder` on, with forward slashes.
pub(crate) fn name_from(folder: &Path, path: &Path) -> Option<String> {
    let names: Option<Vec<&str>> = path
        .strip_prefix(folder)
        .ok()?
        .iter()
        .map(|name| name.to_str())
        .collect();
    Some(names?.join("/"))
}

/// How to look through a folder. It starts with what is near, so that a huge folder somewhere can't
/// hide the rest, and it stops after a number of entries. Leaves out what is hidden or comes from
/// other programs.
#[derive(Clone, Copy)]
pub(crate) struct Walk {
    /// How many levels, counting the files directly in the folder as one.
    depth: usize,
    /// Whether to look behind links.
    links: bool,
    /// The names of folders that stay closed. They are found, but not what is in them.
    closed: fn(&str) -> bool,
    most: Most,
}

/// A file or folder that was found.
pub(crate) struct Entry {
    pub path: PathBuf,
    pub is_file: bool,
    pub is_folder: bool,
}

impl Walk {
    pub fn to(depth: usize) -> Self {
        Self {
            depth,
            links: false,
            closed: |_| false,
            most: MOST,
        }
    }

    /// As deep as a file can be that Mytopus keeps.
    pub fn deep() -> Self {
        Self::to(DEEPEST)
    }

    pub fn closed(self, closed: fn(&str) -> bool) -> Self {
        Self { closed, ..self }
    }

    /// Everything in a folder, in a fixed order. The folder itself may be a link, so the caller has
    /// to look at that.
    pub fn through(self, folder: &Path) -> Vec<Entry> {
        let mut found = Vec::new();
        let mut left = self.most.entries;
        let mut folders = VecDeque::from([(folder.to_owned(), 1)]);
        let mut opened = 0;
        while let Some((folder, level)) = folders.pop_front() {
            if opened == self.most.folders || left == 0 {
                break;
            }
            opened += 1;
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            let mut deeper = Vec::new();
            for entry in entries.take(self.most.in_one.min(left)) {
                left -= 1;
                let Ok(entry) = entry else {
                    continue;
                };
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || is_clutter(&name) {
                    continue;
                }
                let Some(entry) = self.look(&entry, &folder) else {
                    continue;
                };
                if entry.is_folder && level < self.depth && !(self.closed)(&name) {
                    deeper.push((entry.path.clone(), level + 1));
                }
                found.push(entry);
            }
            // Some systems list a folder in another order each time.
            deeper.sort_unstable();
            folders.extend(deeper);
        }
        found.sort_unstable_by(|one, other| one.path.cmp(&other.path));
        found
    }

    fn look(self, entry: &DirEntry, folder: &Path) -> Option<Entry> {
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if !kind.is_symlink() {
            return Some(Entry {
                path,
                is_file: kind.is_file(),
                is_folder: kind.is_dir(),
            });
        }
        let target = fs::canonicalize(&path).ok().filter(|_| self.links)?;
        // A link to a folder around it would never end.
        if fs::canonicalize(folder).ok()?.starts_with(&target) {
            return None;
        }
        Some(Entry {
            path,
            is_file: target.is_file(),
            is_folder: target.is_dir(),
        })
    }
}

fn is_clutter(name: &str) -> bool {
    matches!(
        name,
        "node_modules" | "__pycache__" | "Thumbs.db" | "desktop.ini"
    ) || name.ends_with(".pyc")
}

/// Folders where agents keep chats, logs, copies and the like. There can be tens of thousands of
/// files in them, and nothing in there is something that the agent uses as a skill.
pub(crate) fn is_storage(name: &str) -> bool {
    const NAMES: [&str; 36] = [
        "archived_sessions",
        "backup",
        "backups",
        "builtin",
        "built-in",
        "bundled",
        "cache",
        "caches",
        "chat",
        "chats",
        "checkpoints",
        "conversation",
        "conversations",
        "crashes",
        "file-history",
        "history",
        "log",
        "logs",
        "marketplaces",
        "projects",
        "recordings",
        "session",
        "session-state",
        "sessions",
        "shell-snapshots",
        "site-packages",
        "snapshots",
        "telemetry",
        "temp",
        "threads",
        "tmp",
        "transcripts",
        "trash",
        "venv",
        "worktree",
        "worktrees",
    ];
    NAMES.iter().any(|other| name.eq_ignore_ascii_case(other))
}

/// All files of one skill, by their names from its folder on.
pub(crate) fn skill_files(folder: &Path) -> Vec<(String, PathBuf)> {
    if !is_folder(folder) {
        return Vec::new();
    }
    Walk::deep()
        .through(folder)
        .into_iter()
        .filter(|entry| entry.is_file)
        .filter_map(|entry| Some((name_from(folder, &entry.path)?, entry.path)))
        .collect()
}

/// The folders with a `SKILL.md` in `folder`: directly in it, or at any depth if `deep`. Linked
/// ones only count if `links` is set.
pub(crate) fn skill_folders(folder: &Path, deep: bool, links: bool) -> Vec<PathBuf> {
    let is_there = is_folder(folder) || links && folder.is_dir();
    if !is_there {
        return Vec::new();
    }
    let walk = Walk {
        links,
        ..Walk::to(if deep { DEEPEST } else { 1 }).closed(is_storage)
    };
    let folders = walk.through(folder).into_iter();
    folders
        .filter(|entry| entry.is_folder && has_skill(&entry.path, links))
        .map(|entry| entry.path)
        .collect()
}

/// Whether a `SKILL.md` is directly in the folder.
pub(crate) fn has_skill(folder: &Path, links: bool) -> bool {
    let look: fn(PathBuf) -> io::Result<Metadata> = match links {
        true => fs::metadata,
        false => fs::symlink_metadata,
    };
    look(folder.join("SKILL.md")).is_ok_and(|found| found.is_file())
}

/// The folders directly in `folder`.
pub(crate) fn inside(folder: &Path) -> Vec<PathBuf> {
    if !is_folder(folder) {
        return Vec::new();
    }
    let found = Walk::to(1).through(folder).into_iter();
    found
        .filter(|entry| entry.is_folder)
        .map(|entry| entry.path)
        .collect()
}

/// The name that a skill gives itself in its `SKILL.md`.
pub(crate) fn skill_name(folder: &Path) -> Option<String> {
    let mut top = Vec::new();
    let file = File::open(folder.join("SKILL.md")).ok()?;
    file.take(TOP_OF_FILE).read_to_end(&mut top).ok()?;
    let end = match std::str::from_utf8(&top) {
        Ok(_) => top.len(),
        // The cut may have gone through the middle of a letter.
        Err(error) => error.valid_up_to(),
    };
    name_in(top.get(..end)?)
}

/// The same for the content of a `SKILL.md`.
pub(crate) fn name_in(data: &[u8]) -> Option<String> {
    let (_, text) = decode(data).ok()?;
    let (settings, _) = split(text);
    setting(settings.as_ref()?, "name")
}

/// Splits a Markdown file into the settings at its top (between two lines with `---`) and the rest.
pub(crate) fn split(text: &str) -> (Option<Node>, &str) {
    let is_line = |line: &str| line.trim_end() == "---";
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next().filter(|line| is_line(line)) else {
        return (None, text);
    };
    let mut at = first.len();
    for line in lines {
        if is_line(line) {
            let settings = text.get(first.len()..at).unwrap_or_default();
            let rest = text.get(at + line.len()..).unwrap_or_default();
            return (yaml::read(settings).ok().flatten(), rest);
        }
        at += line.len();
    }
    (None, text)
}

/// One setting from the top of a file, if it is a single word or text.
pub(crate) fn setting(settings: &Node, key: &str) -> Option<String> {
    match &settings.get(&[Step::Key(key)]).ok()??.what {
        What::Text(text) | What::Plain(text) => {
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::files::below;
    use super::*;

    #[test]
    fn patterns() {
        for (pattern, name, fit) in [
            ("keybindings.json", "keybindings.json", true),
            ("keybindings.json", "x/keybindings.json", false),
            ("keybindings.json", "settings.json", false),
            ("themes/*.json", "themes/dark.json", true),
            ("themes/*.json", "themes/x/dark.json", false),
            ("themes/*.json", "themes/.json", false),
            ("themes/*.json", "themes/.x.json", false),
            ("themes/*.json", "themes", false),
            ("agents/**/*.md", "agents/a.md", true),
            ("agents/**/*.md", "agents/team/sub/ä.md", true),
            ("agents/**/*.md", "agents/a.js", false),
            ("agents/**/*.md", "commands/a.md", false),
            ("agents/*/agent.md", "agents/a/agent.md", true),
            ("agents/*/agent.md", "agents/a/other.md", false),
            ("agents/*.agent.md", "agents/x.agent.md", true),
            ("agents/*.agent.md", "agents/x.md", false),
            ("agents/**/*.md", "agents/a/b/c/d/e/f/g/h.md", false),
            ("agents/**/*.md", "", false),
        ] {
            assert_eq!(fits(pattern, name), fit, "{pattern} {name}");
        }
    }

    #[test]
    fn finds_files_and_skills() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for name in [
            "agents/a.md",
            "agents/team/b.md",
            "agents/.hidden/c.md",
            "agents/notes.txt",
            "skills/tea/SKILL.md",
            "skills/tea/scripts/run.py",
            "skills/tea/__pycache__/run.pyc",
            "skills/tea/.env",
            "skills/group/coffee/SKILL.md",
            "skills/.trash/old/SKILL.md",
            "skills/empty/readme.md",
        ] {
            let path = below(root, name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        let names = |found: Vec<(String, PathBuf)>| -> Vec<String> {
            found.into_iter().map(|(name, _)| name).collect()
        };
        assert_eq!(
            names(matching(root, "agents/**/*.md")),
            ["agents/a.md", "agents/team/b.md"]
        );
        assert_eq!(names(matching(root, "agents/*.md")), ["agents/a.md"]);
        assert!(matching(root, "missing/*.md").is_empty());
        let skills = root.join("skills");
        assert_eq!(skill_folders(&skills, false, false), [skills.join("tea")]);
        assert_eq!(
            skill_folders(&skills, true, false),
            [skills.join("group").join("coffee"), skills.join("tea")]
        );
        assert_eq!(
            names(skill_files(&skills.join("tea"))),
            ["SKILL.md", "scripts/run.py"]
        );
    }

    /// A folder with a huge number of files must not hide what is next to it.
    #[test]
    fn a_search_ends_and_starts_with_what_is_near() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let write = |name: &str| {
            let path = below(root, name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        };
        for number in 0..30 {
            write(&format!("a huge/{number}"));
            write(&format!("b many/{number}/x"));
        }
        write("z/deep/tea/SKILL.md");
        let found = |most: Most| {
            let entries = Walk {
                most,
                ..Walk::deep()
            }
            .through(root);
            let names = entries.iter().map(|entry| name_from(root, &entry.path));
            names.map(Option::unwrap).collect::<Vec<_>>()
        };
        let count = |names: &[String], start: &str| {
            let names = names.iter();
            names.filter(|name| name.starts_with(start)).count()
        };
        let all = found(MOST);
        assert_eq!(all.len(), 3 + 30 + 60 + 3);
        let in_one = found(Most { in_one: 10, ..MOST });
        assert_eq!(count(&in_one, "a huge/"), 10);
        assert_eq!(count(&in_one, "z/deep/tea/SKILL.md"), 1);
        let entries = found(Most {
            entries: 70,
            ..MOST
        });
        assert_eq!(entries.len(), 70);
        // All of the second level comes before the third one.
        assert_eq!(count(&entries, "z/deep"), 1);
        // The first level and the three folders in it.
        let folders = found(Most { folders: 4, ..MOST });
        assert_eq!(folders.len(), 3 + 30 + 30 + 1);
    }

    #[test]
    fn storage_is_named_but_not_opened() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for name in ["Logs/SKILL.md", "Logs/a/SKILL.md", "sessions/a/SKILL.md"] {
            let path = below(root, name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        assert_eq!(skill_folders(root, true, false), [root.join("Logs")]);
        assert_eq!(matching(root, "**/*.md").len(), 3);
    }

    #[test]
    fn folders_by_pattern() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        for name in ["plugins/a/x", "plugins/b/x", "plugins/.c/x", "other/d/x"] {
            fs::create_dir_all(below(root, name)).unwrap();
        }
        fs::write(root.join("plugins/file"), "x").unwrap();
        let names = |pattern: &str| -> Vec<String> {
            let found = folders_like(root, pattern).into_iter();
            found.map(|path| name_from(root, &path).unwrap()).collect()
        };
        assert_eq!(names("plugins/*"), ["plugins/a", "plugins/b"]);
        assert_eq!(names("*/a"), ["plugins/a"]);
        assert_eq!(names("plugins/b"), ["plugins/b"]);
        assert_eq!(names("plugins/file"), [""; 0]);
        assert_eq!(names("missing/*"), [""; 0]);
        for (pattern, name, open) in [
            ("commands/**/*.md", "commands/team/a.md", "team/a.md"),
            (".x/commands/*.md", ".x/commands/a.md", "a.md"),
            ("*.md", "a.md", "a.md"),
        ] {
            assert_eq!(open_part(pattern, name), open);
        }
    }

    #[test]
    fn settings_at_the_top() {
        let (settings, rest) = split("---\r\nname: tea\r\npaths: [a]\r\n---\r\nBody\r\n---\r\n");
        let settings = settings.unwrap();
        assert_eq!(setting(&settings, "name").unwrap(), "tea");
        assert_eq!(setting(&settings, "paths"), None);
        assert_eq!(rest, "Body\r\n---\r\n");
        for text in [
            "",
            "Body",
            "---\nname: tea\n",
            "----\nx\n---\n",
            "\n---\na: 1\n---\n",
        ] {
            let (settings, rest) = split(text);
            assert!(settings.is_none());
            assert_eq!(rest, text);
        }
        // Settings that can't be read are none.
        let (settings, rest) = split("---\na: [\n---\nBody");
        assert!(settings.is_none());
        assert_eq!(rest, "Body");
        assert_eq!(
            name_in("---\nname: \"té a\"\n---\n".as_bytes()).unwrap(),
            "té a"
        );
        assert_eq!(name_in(&[0xff, 0xfe]), None);
    }
}
