//! Editors that change only our own part of a file and keep every other byte: comments, order,
//! spaces and line ends.
//!
//! None of them prints a file anew. They read it with a real parser to learn where everything
//! stands, put our text in or take it out there, and read the result again. It must say the same
//! as before plus (or minus) exactly our part, otherwise the file is refused.

pub(crate) mod json;
pub(crate) mod markdown;
pub(crate) mod settings;
pub(crate) mod toml;
pub(crate) mod tree;
pub(crate) mod yaml;

use std::ops::Range;

pub(crate) use settings::{Format, Settings};
pub(crate) use tree::{Node, Step, What};

/// The error is the reason in plain words, as the end of the sentence
/// "... is not in a format Mytopus knows: ". It never holds a part of the file.
pub(crate) type Edit<T> = Result<T, String>;

/// Larger files are refused. The biggest known settings file has a few megabytes.
pub(crate) const LARGEST_FILE: usize = 16 * 1024 * 1024;

/// The invisible mark that some Windows programs put at the start of a text file.
const START_MARK: char = '\u{feff}';

/// Splits a file into "has a mark at the start" and its text.
pub(crate) fn decode(data: &[u8]) -> Edit<(bool, &str)> {
    if data.len() > LARGEST_FILE {
        return Err(format!(
            "it is larger than {} MB",
            LARGEST_FILE / 1024 / 1024
        ));
    }
    let text = std::str::from_utf8(data).map_err(|_| "it is not plain text")?;
    Ok(match text.strip_prefix(START_MARK) {
        Some(rest) => (true, rest),
        None => (false, text),
    })
}

/// The opposite of [`decode`].
pub(crate) fn encode(mark: bool, text: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(text.len() + 3);
    if mark {
        data.extend_from_slice(START_MARK.to_string().as_bytes());
    }
    data.extend_from_slice(text.as_bytes());
    data
}

/// The line end that most lines of a text have.
pub(crate) fn line_end(text: &str) -> &'static str {
    let windows = text.matches("\r\n").count();
    let all = text.matches('\n').count();
    if windows * 2 > all { "\r\n" } else { "\n" }
}

/// Where the line starts that `at` is on.
fn line_start(text: &str, at: usize) -> usize {
    text.get(..at)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |end| end + 1)
}

/// Where the line stops that `at` is on, without its line end.
fn line_stop(text: &str, at: usize) -> usize {
    let rest = text.get(at..).unwrap_or_default();
    let line = rest.split('\n').next().unwrap_or_default();
    at + line.strip_suffix('\r').unwrap_or(line).len()
}

/// The spaces and tabs at the start of the line that `at` is on.
fn indent_at(text: &str, at: usize) -> &str {
    let line = text.get(line_start(text, at)..).unwrap_or_default();
    let words = line.trim_start_matches([' ', '\t']);
    line.get(..line.len() - words.len()).unwrap_or_default()
}

/// Replaces one place in a text.
fn splice(text: &str, place: Range<usize>, new: &str) -> Edit<String> {
    match (text.get(..place.start), text.get(place.end..)) {
        (Some(before), Some(after)) if place.start <= place.end => {
            Ok([before, new, after].concat())
        }
        _ => Err("its parts could not be told apart".into()),
    }
}

/// Puts a block of lines at the end of a text, after an empty line. A text that does not end with
/// a line end stays that way, so that [`take_block`] can give back exactly the old text.
fn append_block(text: &str, block: &str, line_end: &str) -> String {
    if text.is_empty() {
        [block, line_end].concat()
    } else if text.ends_with('\n') {
        [text, line_end, block, line_end].concat()
    } else {
        [text, line_end, line_end, block].concat()
    }
}

/// Takes a block of lines out again, together with what [`append_block`] put around it.
fn take_block(text: &str, place: Range<usize>, line_end: &str) -> Edit<String> {
    let (Some(mut before), Some(mut after)) = (text.get(..place.start), text.get(place.end..))
    else {
        return Err("its parts could not be told apart".into());
    };
    if after.is_empty() {
        for _ in 0..2 {
            before = before.strip_suffix(line_end).unwrap_or(before);
        }
    } else {
        let next_line = |text: &'_ str| {
            let end = ["\r\n", "\n"].iter().find(|end| text.starts_with(**end));
            end.map_or(0, |end| end.len())
        };
        after = after.get(next_line(after)..).unwrap_or_default();
        if before.is_empty() {
            // At the start of the file, the empty line stands behind the block.
            after = after.get(next_line(after)..).unwrap_or_default();
        } else if let Some(shorter) = before.strip_suffix(line_end)
            && shorter.ends_with('\n')
        {
            before = shorter;
        }
    }
    Ok([before, after].concat())
}

/// Takes the whole lines out that `place` touches.
fn take_lines(text: &str, place: Range<usize>) -> Edit<String> {
    let from = line_start(text, place.start);
    let to = line_stop(text, place.end);
    let rest = text.get(to..).unwrap_or_default();
    if let Some(end) = rest.find('\n') {
        return splice(text, from..to + end + 1, "");
    }
    // The last line has no line end. Then the line before it gives up its own.
    let before = text.get(..from).unwrap_or_default();
    let before = before
        .strip_suffix(line_end(text))
        .or_else(|| before.strip_suffix('\n'))
        .unwrap_or(before);
    Ok([before, rest].concat())
}

/// Takes one entry out of a list or section in brackets, for TOML and YAML. Both begin a comment
/// with `#`.
fn cut_in_brackets(text: &str, container: &Node, index: usize) -> Edit<String> {
    let parts = container.parts();
    let entry = parts.get(index).ok_or("the entry is missing")?.clone();
    let before = index.checked_sub(1).and_then(|i| parts.get(i));
    let from = before.map_or(entry.start, |part| part.end);
    // An item that was added behind another one goes together with the comma between them.
    if matches!(container.what, What::List(_)) && text.get(from..entry.start) == Some(", ") {
        return splice(text, from..entry.end, "");
    }
    let next = parts
        .get(index + 1)
        .map_or(container.at.end, |part| part.start);
    if let Some(comma) = comma(text, entry.end..next) {
        let rest = text.get(comma + 1..).unwrap_or_default();
        let space = usize::from(rest.starts_with(' '));
        return splice(text, entry.start..comma + 1 + space, "");
    }
    let text = splice(text, entry.clone(), "")?;
    match comma(&text, from..entry.start) {
        Some(comma) => splice(&text, comma..comma + 1, ""),
        None => Ok(text),
    }
}

/// The first comma in a gap between two entries, but not one in a comment.
fn comma(text: &str, place: Range<usize>) -> Option<usize> {
    let mut comment = false;
    for (at, letter) in text.get(place.clone())?.char_indices() {
        match letter {
            '#' => comment = true,
            '\n' => comment = false,
            ',' if !comment => return Some(place.start + at),
            _ => {}
        }
    }
    None
}

/// Text in double quotes, for TOML and YAML. Both read the escapes of JSON, but they are strict
/// about some invisible characters that JSON lets through.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for letter in serde_json::Value::from(text).to_string().chars() {
        match letter {
            '\u{7f}'..='\u{9f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{feff}'
            | '\u{fffe}'
            | '\u{ffff}' => {
                out.push_str(&format!("\\u{:04x}", u32::from(letter)));
            }
            _ => out.push(letter),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn keeps_the_mark_at_the_start() {
        let (mark, text) = decode("\u{feff}a".as_bytes()).unwrap();
        assert_eq!((mark, text), (true, "a"));
        assert_eq!(encode(true, "a"), "\u{feff}a".as_bytes());
        assert_eq!(encode(false, "a"), b"a");
    }

    #[test]
    fn refuses_what_is_not_text() {
        assert!(decode(&[0xff, 0xfe, b'a', 0]).is_err());
        assert!(decode(&vec![b' '; LARGEST_FILE + 1]).is_err());
    }

    #[test]
    fn finds_the_usual_line_end() {
        assert_eq!(line_end(""), "\n");
        assert_eq!(line_end("a\r\nb"), "\r\n");
        assert_eq!(line_end("a\r\nb\nc\n"), "\n");
    }

    proptest! {
        #[test]
        fn a_block_leaves_no_trace(text in "[ab \r\n]{0,12}", end in prop_oneof!["\n", "\r\n"]) {
            let block = format!("x{end}y");
            let with = append_block(&text, &block, &end);
            let start = with.find(&block).unwrap();
            prop_assert_eq!(take_block(&with, start..start + block.len(), &end).unwrap(), text);
        }
    }
}
