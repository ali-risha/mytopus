//! Names for files and folders that are safe on Windows, Mac and Linux at the same time.
//!
//! The brain folder travels between different kinds of computers, and its names come from
//! titles that people and agents made up. So a name must not mean anything special on any of
//! these systems, and two names must not differ only in a way that one of them ignores.

use std::sync::LazyLock;

use regex::Regex;
use thiserror::Error;

/// Longest path that [`check_rel_path`] accepts. Leaves room for the person's own folder in
/// front of it, because many Windows programs stop at 260 characters.
pub const MAX_PATH_BYTES: usize = 200;
/// Most names in one path, counting the folders and the file.
pub const MAX_PATH_LEVELS: usize = 8;

const MAX_SLUG_CHARS: usize = 60;
const MAX_SLUG_BYTES: usize = 120;
/// Only this much of a title is looked at, which bounds the work for a hostile one.
const MAX_TITLE_BYTES: usize = 4000;

/// A letter or digit of any script and all that belongs to it, such as the vowel signs of
/// Hindi and the tone marks of Thai.
static WORD: LazyLock<Regex> = LazyLock::new(|| fixed(r"[\p{L}\p{N}][\p{L}\p{N}\p{M}]*"));
/// One character with its marks. Cutting inside would change what the reader sees.
static CLUSTER: LazyLock<Regex> = LazyLock::new(|| fixed(r"\P{M}\p{M}*"));

fn fixed(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern that the tests use")
}

/// Why a path was refused. The texts are for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PathProblem {
    #[error("a part of the name is empty")]
    Empty,
    #[error("the name is too long")]
    TooLong,
    #[error("there are too many folders inside each other")]
    TooDeep,
    #[error("the name points to another folder")]
    OtherFolder,
    #[error("the name contains one of the characters \\ : * ? \" < > |, which Windows can't store")]
    BadCharacter,
    #[error("the name contains an invisible character")]
    Invisible,
    #[error("the name ends with a dot or a space, which Windows can't store")]
    BadEnding,
    #[error("Windows keeps this name for itself")]
    Reserved,
    #[error("the name .git is only for Git itself")]
    Git,
}

/// Part of a file name made from a title in any language.
///
/// Letters and digits stay, in lower case, and everything between them becomes one dash. The
/// result is never empty and always passes [`check_rel_path`], also with an ending like `.md`.
/// Different titles can give the same result, so the caller still has to look for a free name.
pub fn slug(title: &str) -> String {
    let title: String = title[..title.floor_char_boundary(MAX_TITLE_BYTES)]
        .chars()
        .filter(|c| !is_invisible(*c))
        .collect();
    let words: Vec<String> = WORD
        .find_iter(&title)
        .map(|word| word.as_str().to_lowercase())
        .collect();
    let name = shorten(&words.join("-")).to_owned();
    if name.is_empty() {
        "untitled".to_owned()
    } else if is_reserved(&name) {
        name + "-1"
    } else {
        name
    }
}

/// Cut to the longest allowed slug: after a whole word if at least half of the room is used
/// then, otherwise inside the word, as in languages without spaces.
fn shorten(name: &str) -> &str {
    let mut chars = 0;
    let mut end = 0;
    for cluster in CLUSTER.find_iter(name) {
        chars += cluster.as_str().chars().count();
        if chars > MAX_SLUG_CHARS || cluster.end() > MAX_SLUG_BYTES {
            break;
        }
        end = cluster.end();
    }
    if end == name.len() {
        return name;
    }
    if end == 0 {
        // One letter with a heap of marks. They can't all stay.
        end = name.floor_char_boundary(MAX_SLUG_CHARS);
    }
    let cut = &name[..end];
    if name[end..].starts_with('-') {
        return cut;
    }
    match cut.rfind('-') {
        Some(dash) if dash >= end / 2 => &cut[..dash],
        _ => cut.trim_end_matches('-'),
    }
}

/// Accept only a harmless path inside a folder, written with forward slashes, that every
/// system stores under exactly this name.
pub fn check_rel_path(path: &str) -> Result<(), PathProblem> {
    if path.len() > MAX_PATH_BYTES {
        return Err(PathProblem::TooLong);
    }
    if path.split('/').count() > MAX_PATH_LEVELS {
        return Err(PathProblem::TooDeep);
    }
    path.split('/').try_for_each(check_part)
}

fn check_part(part: &str) -> Result<(), PathProblem> {
    if part.is_empty() {
        return Err(PathProblem::Empty);
    }
    if part == "." || part == ".." {
        return Err(PathProblem::OtherFolder);
    }
    if part.contains(['\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(PathProblem::BadCharacter);
    }
    if part.contains(|c: char| c.is_control() || is_invisible(c)) {
        return Err(PathProblem::Invisible);
    }
    if part.ends_with(|c: char| c == '.' || c.is_whitespace()) {
        return Err(PathProblem::BadEnding);
    }
    if is_reserved(part) {
        return Err(PathProblem::Reserved);
    }
    if is_git(&fold(part)) {
        return Err(PathProblem::Git);
    }
    Ok(())
}

/// Could these two names, or two whole paths, be the same file on a system that ignores upper
/// and lower case, such as Windows and most Macs? When in doubt, the answer is yes.
pub fn same_file_name(a: &str, b: &str) -> bool {
    a == b || a.split('/').map(fold).eq(b.split('/').map(fold))
}

/// The form in which names are compared. Going through capital letters also joins letters that
/// have several small forms, such as `ß` and `ss` or the two forms of the Greek sigma.
fn fold(part: &str) -> String {
    part.trim_end_matches(['.', ' '])
        .chars()
        .filter(|c| !is_invisible(*c))
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

/// `.git`, or the short name that Windows gives to a `.git` folder, such as `GIT~1`.
fn is_git(folded: &str) -> bool {
    folded == ".git"
        || folded
            .strip_prefix("git~")
            .is_some_and(|number| number.starts_with(|c: char| c.is_ascii_digit()))
}

/// Names of devices on Windows. An ending does not help: `nul.txt` is still the device `nul`.
fn is_reserved(part: &str) -> bool {
    let name = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
    let name = name.to_lowercase();
    let port = name.strip_prefix("com").or(name.strip_prefix("lpt"));
    ["con", "prn", "aux", "nul", "conin$", "conout$", "clock$"].contains(&name.as_str())
        || port.is_some_and(|number| {
            let mut chars = number.chars();
            matches!(chars.next(), Some('0'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
}

/// Characters that nobody can see: zero-width characters, direction changes, tags, blank
/// letters and code points that are no characters at all.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fdd0}'..='\u{fdef}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{1bca0}'..='\u{1bca3}' | '\u{1d159}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}')
        || u32::from(c) & 0xfffe == 0xfffe
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn slugs_in_many_languages() {
        for (title, expected) in [
            ("Hello, World!", "hello-world"),
            ("  --Build & test: 2nd try--  ", "build-test-2nd-try"),
            ("Über Größe", "über-größe"),
            ("Préférences d'été", "préférences-d-été"),
            ("ΟΔΟΣ ΑΘΗΝΩΝ", "οδος-αθηνων"),
            ("Привет, МИР", "привет-мир"),
            ("إعدادات المشروع", "إعدادات-المشروع"),
            ("הגדרות הפרויקט", "הגדרות-הפרויקט"),
            ("क्या है यह?", "क्या-है-यह"),
            ("น้ำดื่ม ที่ชอบ", "น้ำดื่ม-ที่ชอบ"),
            ("プロジェクトの設定", "プロジェクトの設定"),
            ("我的项目（第二版）", "我的项目-第二版"),
            ("한국어 설정", "한국어-설정"),
            ("٣ أيام", "٣-أيام"),
            ("party 🎉🎉 plan", "party-plan"),
        ] {
            assert_eq!(slug(title), expected, "{title}");
        }
    }

    #[test]
    fn slug_is_never_empty_or_reserved() {
        for empty in [
            "",
            " ",
            "...",
            "🎉",
            "---",
            "\u{202e}",
            "\u{3164}\u{301}",
            "\0",
        ] {
            assert_eq!(slug(empty), "untitled", "{empty:?}");
        }
        for (title, expected) in [
            ("CON", "con-1"),
            ("nul", "nul-1"),
            ("Com1", "com1-1"),
            ("LPT9", "lpt9-1"),
            ("com¹", "com¹-1"),
            ("con.", "con-1"),
            ("Console", "console"),
            ("com10", "com10"),
        ] {
            assert_eq!(slug(title), expected, "{title}");
        }
    }

    #[test]
    fn slug_drops_what_nobody_can_see() {
        assert_eq!(
            slug("pass\u{200b}word\u{202e} list\u{e0041}"),
            "password-list"
        );
        assert_eq!(slug("\u{feff}notes"), "notes");
        assert_eq!(slug("a\0b\nc"), "a-b-c");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("C:\\Windows"), "c-windows");
    }

    #[test]
    fn long_titles_are_cut_after_a_word() {
        let name =
            slug("The quick brown fox jumps over the lazy dog and runs into the deep forest");
        assert_eq!(
            name,
            "the-quick-brown-fox-jumps-over-the-lazy-dog-and-runs-into"
        );
        // Exactly full: nothing is lost.
        let full = format!("{} {}", "a".repeat(30), "b".repeat(29));
        assert_eq!(slug(&full), full.replace(' ', "-"));
        // The word ends exactly where the room ends.
        assert_eq!(slug(&format!("{full} c")), full.replace(' ', "-"));
        // One long word.
        assert_eq!(slug(&"x".repeat(5000)), "x".repeat(60));
        assert_eq!(
            slug(&format!("a {}", "x".repeat(100))),
            format!("a-{}", "x".repeat(58))
        );
        // Chinese needs three bytes per letter.
        assert_eq!(slug(&"长".repeat(100)), "长".repeat(40));
        // A letter keeps its marks: this one needs six bytes with its vowel sign.
        assert_eq!(slug(&"कि".repeat(50)), "कि".repeat(20));
        let odd = format!("a{}", "कि".repeat(50));
        assert_eq!(slug(&odd), format!("a{}", "कि".repeat(19)));
        // A letter with thousands of marks.
        let zalgo = format!("a{}", "\u{316}".repeat(3000));
        assert!(slug(&zalgo).len() <= 120 && slug(&zalgo).starts_with('a'));
    }

    #[test]
    fn good_paths() {
        for path in [
            "a",
            "personal/facts/hello-world.md",
            "personal/skills/pdf tools/SKILL.md",
            "日本語/メモ　帳.md",
            "مشروع/ملاحظات.md",
            "party 🎉.md",
            ".gitignore",
            ".github/workflows/ci.yml",
            "git/readme",
            "git~x",
            "a/b/c/d/e/f/g/h",
            "console.txt",
            "com10",
            "COM",
            "null",
            "a..b",
            "...a",
            "-rf",
            "50% & more; $5 'x' `y`",
        ] {
            assert_eq!(check_rel_path(path), Ok(()), "{path}");
        }
        assert_eq!(check_rel_path(&"a".repeat(200)), Ok(()));
    }

    #[test]
    fn bad_paths() {
        use PathProblem::*;
        for (path, problem) in [
            ("", Empty),
            ("/", Empty),
            ("/etc/passwd", Empty),
            ("//server/share", Empty),
            ("a//b", Empty),
            ("a/", Empty),
            (".", OtherFolder),
            ("..", OtherFolder),
            ("../a", OtherFolder),
            ("a/../b", OtherFolder),
            ("a/./b", OtherFolder),
            ("a\\b", BadCharacter),
            ("..\\a", BadCharacter),
            ("C:/a", BadCharacter),
            ("C:a", BadCharacter),
            ("a.txt:stream", BadCharacter),
            ("a?", BadCharacter),
            ("a*b", BadCharacter),
            ("<a>", BadCharacter),
            ("a|b", BadCharacter),
            ("\"a\"", BadCharacter),
            ("a\0b", Invisible),
            ("a\nb", Invisible),
            ("a\tb", Invisible),
            ("a\u{7f}", Invisible),
            ("a\u{85}b", Invisible),
            ("a\u{200b}b", Invisible),
            ("a\u{200d}b", Invisible),
            ("a\u{202e}txt.exe", Invisible),
            ("a\u{2066}b", Invisible),
            ("\u{feff}a", Invisible),
            ("a\u{ad}b", Invisible),
            ("a\u{3164}", Invisible),
            ("a\u{e0061}", Invisible),
            ("a\u{ffff}", Invisible),
            ("a.", BadEnding),
            ("...", BadEnding),
            ("a ", BadEnding),
            ("a /b", BadEnding),
            ("a\u{a0}", BadEnding),
            ("a\u{3000}", BadEnding),
            ("con", Reserved),
            ("CON", Reserved),
            ("a/nul.txt", Reserved),
            ("Nul.tar.gz", Reserved),
            ("aux .c", Reserved),
            ("com1", Reserved),
            ("COM¹.md", Reserved),
            ("lpt0", Reserved),
            ("CONIN$", Reserved),
            (".git", Git),
            (".GIT/config", Git),
            ("a/.Git/hooks/pre-commit", Git),
            ("GIT~1", Git),
            ("git~2/config", Git),
            (".g\u{131}t", Git),
        ] {
            assert_eq!(check_rel_path(path), Err(problem), "{path:?}");
        }
        assert_eq!(check_rel_path(&"a".repeat(201)), Err(TooLong));
        assert_eq!(check_rel_path("a/b/c/d/e/f/g/h/i"), Err(TooDeep));
        assert_eq!(check_rel_path(&"/".repeat(150)), Err(TooDeep));
    }

    #[test]
    fn same_names() {
        for (a, b) in [
            ("a", "a"),
            ("Readme.MD", "README.md"),
            ("STRASSE", "straße"),
            ("STRAẞE", "straße"),
            ("ΟΔΟΣ", "οδος"),
            ("οδοσ", "οδος"),
            ("ПРИВЕТ", "привет"),
            ("\u{212a}elvin", "kelvin"),
            ("note", "note."),
            ("note", "no\u{200d}te"),
            ("A/b.md", "a/B.md"),
        ] {
            assert!(same_file_name(a, b) && same_file_name(b, a), "{a} {b}");
        }
        for (a, b) in [
            ("a", "b"),
            ("a", ""),
            ("résumé", "resume"),
            ("a/b", "ab"),
            ("a", "a/a"),
        ] {
            assert!(!same_file_name(a, b) && !same_file_name(b, a), "{a} {b}");
        }
    }

    proptest! {
        #[test]
        fn any_title_gives_a_good_name(title in "\\PC{0,80}|[\\x00-\\x7f]{0,200}|.{0,300}") {
            let name = slug(&title);
            prop_assert!(!name.is_empty());
            prop_assert!(name.chars().count() <= 62 && name.len() <= 122, "{name:?}");
            prop_assert_eq!(check_rel_path(&name), Ok(()));
            prop_assert_eq!(check_rel_path(&format!("{name}.md")), Ok(()));
            prop_assert!(!name.starts_with('-') && !name.ends_with('-') && !name.contains("--"));
            prop_assert_eq!(&slug(&name), &name);
        }

        #[test]
        fn accepted_paths_stay_inside_their_folder(path in "[a-zA-Z.~ :/\\\\\u{200d}-]{0,40}") {
            if check_rel_path(&path).is_ok() {
                let parts: Vec<_> = std::path::Path::new(&path).components().collect();
                prop_assert_eq!(parts.len(), path.split('/').count());
                for part in parts {
                    prop_assert!(matches!(part, std::path::Component::Normal(_)));
                }
            }
        }
    }
}
