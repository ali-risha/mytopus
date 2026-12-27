//! Ready-made commands. Every agent has its own form for them, but nearly all understand skills.
//! So a command also goes into the brain as a skill, and other agents can use it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mytopus_core::names::{check_rel_path, slug};

use super::edit::decode;
use super::find::{first_line, shorten};
use super::folders::{fits, matching, open_part, setting, split};
use crate::Skill;

/// Longest description, in characters. Agents don't read more than about a thousand.
const LONGEST_ABOUT: usize = 1_000;
/// The same if it is only the first line of the text.
const LONGEST_LINE: usize = 200;

/// All files in a folder that fit one of the patterns, with the part of their names that the
/// pattern leaves open: `team/deploy.md` for `commands/team/deploy.md`.
pub(crate) fn commands(folder: &Path, patterns: &[&str]) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    for pattern in patterns {
        for (name, path) in matching(folder, pattern) {
            if check_rel_path(&name).is_ok() {
                found.insert(path, open_part(pattern, &name).to_owned());
            }
        }
    }
    found
}

/// The same for a single name. `None` if it is not the name of a command.
pub(crate) fn command_name<'a>(patterns: &[&str], name: &'a str) -> Option<&'a str> {
    let pattern = patterns.iter().find(|pattern| fits(pattern, name))?;
    Some(open_part(pattern, name))
}

/// Writes a command as a skill. The same command always gives the same bytes, also with other line
/// ends. `None` if it is empty or not a text.
pub(crate) fn as_skill(name: &str, data: &[u8]) -> Option<Skill> {
    let (_, text) = decode(data).ok()?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let (settings, text) = split(&text);
    let text = text.trim_start_matches('\n').trim_end();
    if text.trim().is_empty() {
        return None;
    }
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let name = slug(&stem.replace('/', "-"));

    let about = settings.and_then(|settings| setting(&settings, "description"));
    let about = about.map(|about| shorten(&one_line(&about), LONGEST_ABOUT));
    let first = || first_line(text).map(|line| shorten(&one_line(&line), LONGEST_LINE));
    let about = about.or_else(first).unwrap_or_else(|| name.clone());

    let mut parts = vec![format!(
        "---\nname: {}\ndescription: {}\n---",
        quoted(&name),
        quoted(&about)
    )];
    parts.extend(explanation(text));
    parts.push(text.to_owned());
    let text = parts.join("\n\n") + "\n";
    let files = BTreeMap::from([("SKILL.md".to_owned(), text.into_bytes())]);
    Some(Skill { name, files })
}

fn one_line(text: &str) -> String {
    let text = text.replace(char::is_control, " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A text between quotes. YAML reads those of JSON as well.
fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Says in plain words what the signs in a command mean, because only some agents replace them.
fn explanation(text: &str) -> Option<String> {
    let mut sentences = Vec::new();
    if text.contains("$ARGUMENTS") {
        sentences.push(
            "In this text, `$ARGUMENTS` stands for what the person wrote after the name of this \
             skill.",
        );
    }
    if has_numbers(text) {
        sentences.push(
            "In this text, `$1` stands for the first word that the person wrote after the name of \
             this skill, `$2` for the second one, and so on.",
        );
    }
    if has_programs(text) {
        // Without an example, because some agents would run it.
        sentences.push(
            "Where an exclamation mark stands directly before a command between backticks, run \
             that command first and use what it prints in its place. If you usually ask the person \
             before you run a command, ask here, too.",
        );
    }
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// Whether there is a `$1`, `$2` and so on that is not the price of something.
fn has_numbers(text: &str) -> bool {
    let mut parts = text.split('$').skip(1);
    parts.any(|rest| {
        let mut letters = rest.chars();
        let is_number = matches!(letters.next(), Some('1'..='9'));
        let is_digit = |letter: Option<char>| letter.is_some_and(|c| c.is_ascii_digit());
        let goes_on = match letters.next() {
            Some('.' | ',') => is_digit(letters.next()),
            next => is_digit(next),
        };
        is_number && !goes_on
    })
}

/// Whether there is a command such as `` !`git status` ``.
fn has_programs(text: &str) -> bool {
    text.lines().any(|line| {
        line.match_indices("!`").any(|(at, sign)| {
            let before = line.get(..at).unwrap_or_default();
            let after = line.get(at + sign.len()..).unwrap_or_default();
            let is_free = before.is_empty() || before.ends_with(char::is_whitespace);
            is_free && after.find('`').is_some_and(|end| end > 0)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::folders::name_in;
    use super::*;

    fn written(name: &str, text: &str) -> (String, String) {
        let skill = as_skill(name, text.as_bytes()).unwrap();
        assert_eq!(skill.files.len(), 1);
        let text = String::from_utf8(skill.files["SKILL.md"].clone()).unwrap();
        assert_eq!(name_in(text.as_bytes()).unwrap(), skill.name);
        (skill.name, text)
    }

    #[test]
    fn a_command_becomes_a_skill() {
        let (name, text) = written(
            "team/Deploy_it.md",
            "---\r\ndescription: 'Deploy: \"now\"'\r\nallowed-tools: Bash\r\n---\r\n\r\nDeploy.\r\n\
             \r\nThen rest.\r\n",
        );
        assert_eq!(name, "team-deploy-it");
        assert_eq!(
            text,
            "---\nname: \"team-deploy-it\"\ndescription: \"Deploy: \\\"now\\\"\"\n---\n\nDeploy.\n\n\
             Then rest.\n"
        );
        let same =
            "---\ndescription: 'Deploy: \"now\"'\nallowed-tools: Bash\n---\nDeploy.\n\nThen rest.";
        assert_eq!(written("team/Deploy_it.md", same).1, text);
        assert_eq!(
            written("team/Deploy_it.md", &format!("\u{feff}{same}")).1,
            text
        );
    }

    #[test]
    fn the_first_line_describes_it_if_nothing_else_does() {
        let about = |text: &str| {
            let (_, text) = written("x.md", text);
            let (settings, _) = split(&text);
            setting(&settings.unwrap(), "description").unwrap()
        };
        assert_eq!(about("\n\n# Make **tea**\n\nGreen."), "Make tea");
        assert_eq!(
            about("---\nmodel: x\n---\n- one: two # three"),
            "one: two # three"
        );
        assert_eq!(about("a\u{7}\tb\\n \"c\""), "a b\\n \"c\"");
        assert_eq!(about("---"), "x");
        let long = about(&"tea ".repeat(500));
        assert!(long.chars().count() <= LONGEST_LINE + 1 && long.ends_with("tea…"));
        assert_eq!(
            about("---\ndescription: |\n  one\n  two\n---\nx"),
            "one two"
        );
    }

    #[test]
    fn names_are_safe() {
        for (name, safe) in [
            ("../../x.md", "x"),
            ("Été/日本.md", "été-日本"),
            ("a.b.md", "a-b"),
            ("nul.md", "nul-1"),
            ("!.md", "untitled"),
            ("true.md", "true"),
            ("12.md", "12"),
        ] {
            assert_eq!(written(name, "Text.").0, safe, "{name}");
        }
    }

    #[test]
    fn signs_are_explained() {
        for (text, arguments, numbers, programs) in [
            ("Fix it.", false, false, false),
            ("Fix $ARGUMENTS.", true, false, false),
            ("Fix $1, then $2.", false, true, false),
            ("Fix $ARGUMENTS[0] and $1", true, true, false),
            (
                "It costs $100, $2.50 or $3,000 in $US$",
                false,
                false,
                false,
            ),
            ("Now: !`git status`", false, false, true),
            ("Wow!`code` and !`` and !` alone", false, false, false),
        ] {
            let (_, whole) = written("x.md", text);
            assert!(whole.ends_with(&format!("\n\n{text}\n")));
            let said = explanation(text).unwrap_or_default();
            assert!(whole.contains(&said), "{text}");
            assert_eq!(said.contains("`$ARGUMENTS`"), arguments, "{text}");
            assert_eq!(said.contains("`$1`"), numbers, "{text}");
            assert_eq!(said.contains("exclamation"), programs, "{text}");
            assert_eq!(said.is_empty(), !(arguments || numbers || programs));
            // Claude Code would run a command in there.
            assert!(!has_programs(&said));
        }
    }

    #[test]
    fn empty_ones_are_left_out() {
        for text in ["", " \r\n", "---\ndescription: x\n---\n\n", "\u{feff}"] {
            assert_eq!(as_skill("x.md", text.as_bytes()), None, "{text:?}");
        }
        assert_eq!(as_skill("x.md", b"\xff\xfe"), None);
    }
}
