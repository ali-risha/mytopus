//! Looking through folders: patterns for file names, and skill folders.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use mytopus_core::names::MAX_PATH_LEVELS as DEEPEST;
use walkdir::WalkDir;

use super::edit::{Node, Step, What, decode, yaml};

/// More entries than this in one folder are not looked at. It keeps a huge folder from stopping
/// everything.
const MOST_ENTRIES: usize = 20_000;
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
    let fixed = words.iter().take_while(|word| !word.contains('*')).count();
    let start = words
        .iter()
        .take(fixed)
        .fold(folder.to_owned(), |path, word| path.join(word));
    let depth = match words.contains(&"**") {
        true => DEEPEST,
        false => words.len() - fixed,
    };
    if !is_real(&start, folder) {
        return Vec::new();
    }
    walk(&start, depth, false)
        .filter(|path| is_file(path))
        .filter_map(|path| Some((name_from(folder, &path)?, path)))
        .filter(|(name, _)| fits(pattern, name))
        .collect()
}

/// Whether no link is on the way from `folder` to `path`.
fn is_real(path: &Path, folder: &Path) -> bool {
    path.ancestors()
        .take_while(|part| *part != folder)
        .all(|part| fs::symlink_metadata(part).is_ok_and(|found| !found.is_symlink()))
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_file())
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

/// Everything in a folder, the folder itself included, in a fixed order. Leaves out what is
/// hidden or comes from other programs.
fn walk(folder: &Path, depth: usize, links: bool) -> impl Iterator<Item = PathBuf> {
    WalkDir::new(folder)
        .follow_links(links)
        .follow_root_links(links)
        .max_depth(depth)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || !(name.starts_with('.') || is_clutter(&name))
        })
        .filter_map(Result::ok)
        .take(MOST_ENTRIES)
        .map(walkdir::DirEntry::into_path)
}

fn is_clutter(name: &str) -> bool {
    matches!(
        name,
        "node_modules" | "__pycache__" | "Thumbs.db" | "desktop.ini"
    ) || name.ends_with(".pyc")
}

/// All files of one skill, by their names from its folder on.
pub(crate) fn skill_files(folder: &Path) -> Vec<(String, PathBuf)> {
    walk(folder, DEEPEST, false)
        .filter(|path| is_file(path))
        .filter_map(|path| Some((name_from(folder, &path)?, path)))
        .collect()
}

/// The folders with a `SKILL.md` in `folder`: directly in it, or at any depth if `deep`. Linked
/// ones only count if `links` is set.
pub(crate) fn skill_folders(folder: &Path, deep: bool, links: bool) -> Vec<PathBuf> {
    let depth = if deep { DEEPEST } else { 1 };
    let look = |path: &Path| match links {
        true => fs::metadata(path),
        false => fs::symlink_metadata(path),
    };
    let is_skill = |path: &PathBuf| {
        path != folder
            && look(path).is_ok_and(|found| found.is_dir())
            && look(&path.join("SKILL.md")).is_ok_and(|found| found.is_file())
    };
    walk(folder, depth, links).filter(is_skill).collect()
}

/// The folders directly in `folder`.
pub(crate) fn inside(folder: &Path) -> Vec<PathBuf> {
    walk(folder, 1, false)
        .filter(|path| path != folder)
        .filter(|path| fs::symlink_metadata(path).is_ok_and(|found| found.is_dir()))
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
