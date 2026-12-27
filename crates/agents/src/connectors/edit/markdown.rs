//! The Mytopus part of a Markdown file: everything between two marker lines. The markers are HTML
//! comments, so they don't show up where the file is displayed.

use std::collections::BTreeSet;
use std::ops::Range;

use super::{Edit, append_block, line_end, splice, take_block};

/// How our part starts, whatever comes after it in the same line.
pub(crate) const START: &str = "<!-- mytopus:start";
const START_LINE: &str = "<!-- mytopus:start (Mytopus keeps this part up to date. Changes in here \
                          are replaced, changes outside stay.) -->";
const END_LINE: &str = "<!-- mytopus:end -->";

/// Puts `block` between the markers, or takes the whole part out if `block` is empty.
pub(crate) fn set(text: &str, block: &str) -> Edit<String> {
    let old = find(text)?;
    if block.trim().is_empty() {
        return match old {
            Some(old) => take_block(text, old.place, old.line_end),
            None => Ok(text.to_owned()),
        };
    }
    match old {
        Some(old) => splice(text, old.place, &part(block, old.line_end)),
        None => {
            let line_end = line_end(text);
            Ok(append_block(text, &part(block, line_end), line_end))
        }
    }
}

/// The text without the Mytopus part.
pub(crate) fn without(text: &str) -> Edit<String> {
    set(text, "")
}

/// Whether the text has a Mytopus part.
pub(crate) fn has_part(text: &str) -> bool {
    !matches!(find(text), Ok(None))
}

struct Part {
    place: Range<usize>,
    line_end: &'static str,
}

/// Finds the part. The marker lines must be there exactly once and in the right order, otherwise
/// nobody can say which text is ours.
fn find(text: &str) -> Edit<Option<Part>> {
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let words = line.trim();
        let from = at + (line.len() - line.trim_start().len());
        if words.starts_with(START) && words.ends_with("-->") {
            let line_end = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
            starts.push((from, line_end));
        } else if words == END_LINE {
            ends.push(from + words.len());
        }
        at += line.len();
    }
    match (starts.as_slice(), ends.as_slice()) {
        ([], []) => Ok(None),
        ([(start, line_end)], [end]) if start < end => Ok(Some(Part {
            place: *start..*end,
            line_end,
        })),
        _ => Err("the two lines that mark the Mytopus part are damaged. \
                  Delete that part, then Mytopus adds it again"
            .into()),
    }
}

fn part(block: &str, line_end: &str) -> String {
    let block = harmless(block);
    let lines: Vec<&str> = std::iter::once(START_LINE)
        .chain(block.lines())
        .chain([END_LINE])
        .collect();
    lines.join(line_end)
}

/// Makes sure that nothing inside our part has an effect outside of it: no marker lines, no code
/// block that is left open (the text may have been cut), and no `@file`, which makes some agents
/// load that file.
fn harmless(block: &str) -> String {
    let block = block.replace("\r\n", "\n").replace('\r', "\n");
    let block = block.replace("<!-- mytopus:", "<!-- mytopus ");
    let mut lines: Vec<String> = Vec::new();
    let mut fence: Option<Fence> = None;
    // Set while it is not certain what is code on a line, until the next paragraph.
    let mut unclear = false;
    for line in block.trim_matches('\n').split('\n') {
        match &fence {
            Some(open) => {
                if open.closed_by(line) {
                    fence = None;
                }
                lines.push(line.to_owned());
            }
            None => {
                fence = Fence::opened_by(line);
                if fence.is_some() || line.trim().is_empty() {
                    unclear = false;
                } else {
                    unclear |= line.contains(['<', '|', '\\'])
                        || line.contains("``")
                        || line.matches('`').count() % 2 == 1
                        || has_links_in_code(line);
                }
                lines.push(if fence.is_some() {
                    line.to_owned()
                } else {
                    without_imports(line, !unclear)
                });
            }
        }
    }
    if let Some(open) = fence {
        lines.push(open.sign.to_string().repeat(open.length));
    }
    lines.join("\n")
}

/// Some programs look for links before they look for code. For them, such a line has its code in
/// other places.
fn has_links_in_code(line: &str) -> bool {
    let mut code = line.split('`').skip(1).step_by(2);
    code.any(|code| code.contains(['[', ']']))
}

/// Everything that could be an import, wherever it is.
pub(crate) fn imports(text: &str) -> BTreeSet<&str> {
    let parts = text.match_indices('@').filter(|(at, _)| {
        let before = text
            .get(..*at)
            .and_then(|before| before.chars().next_back());
        !before.is_some_and(char::is_alphanumeric)
    });
    let words = parts.filter_map(|(at, _)| text.get(at..)?.split_whitespace().next());
    words.filter(|word| *word != "@").collect()
}

/// Puts a space behind each `@` that could start an import such as `@~/notes.md`. E-mail addresses
/// stay as they are, and so does code between backticks, where agents don't look for imports.
fn without_imports(line: &str, code_is_clear: bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_code = false;
    let mut before: Option<char> = None;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        out.push(letter);
        if letter == '`' {
            in_code = !in_code;
        }
        let starts_a_word = !before.is_some_and(|c| c.is_alphanumeric());
        let word_follows = letters.peek().is_some_and(|c| !c.is_whitespace());
        if letter == '@' && starts_a_word && word_follows && !(in_code && code_is_clear) {
            out.push(' ');
        }
        before = Some(letter);
    }
    out
}

/// The line that opens a block of code.
struct Fence {
    sign: char,
    length: usize,
}

impl Fence {
    fn opened_by(line: &str) -> Option<Self> {
        let (sign, length, rest) = Self::split(line)?;
        // A line such as ```code``` is not the start of a block.
        (sign != '`' || !rest.contains('`')).then_some(Self { sign, length })
    }

    fn closed_by(&self, line: &str) -> bool {
        Self::split(line).is_some_and(|(sign, length, rest)| {
            sign == self.sign && length >= self.length && rest.trim().is_empty()
        })
    }

    fn split(line: &str) -> Option<(char, usize, &str)> {
        let words = line.trim_start_matches(' ');
        if line.len() - words.len() > 3 {
            return None;
        }
        let sign = words.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let rest = words.trim_start_matches(sign);
        let length = words.len() - rest.len();
        (length >= 3).then_some((sign, length, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn adds_replaces_and_removes() {
        let text = "# Mine\r\n\r\nBe brief.\r\n";
        let one = set(text, "Facts:\n- likes tea\n").unwrap();
        assert_eq!(
            one,
            format!("{text}\r\n{START_LINE}\r\nFacts:\r\n- likes tea\r\n{END_LINE}\r\n")
        );
        assert_eq!(set(&one, "Facts:\n- likes tea").unwrap(), one);
        let more = format!("Top\r\n{one}Below\r\n");
        let two = set(&more, "Other").unwrap();
        assert_eq!(
            two,
            format!("Top\r\n{text}\r\n{START_LINE}\r\nOther\r\n{END_LINE}\r\nBelow\r\n")
        );
        assert_eq!(without(&two).unwrap(), format!("Top\r\n{text}Below\r\n"));
        assert_eq!(without(&one).unwrap(), text);
        assert!(has_part(&one));
        assert!(!has_part(text));
    }

    #[test]
    fn damaged_markers_are_refused() {
        let good = set("", "x").unwrap();
        for text in [
            good.replace(END_LINE, ""),
            good.replace(START_LINE, ""),
            format!("{good}{good}"),
            format!("{END_LINE}\n{START_LINE}\n"),
        ] {
            assert!(set(&text, "y").is_err(), "{text}");
            assert!(without(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn our_text_can_not_break_out() {
        let text = format!("a\n{END_LINE}\n{START_LINE}\n```sh\necho");
        let new = set("Mine\n", &text).unwrap();
        assert_eq!(without(&new).unwrap(), "Mine\n");
        assert!(new.contains("```sh\necho\n```\n<!-- mytopus:end -->"));
        // The closing line must fit the opening one.
        assert!(
            set("", "~~~~ x\n```\n~~~")
                .unwrap()
                .contains("~~~\n~~~~\n<!--")
        );
        assert!(!set("", "```\nx\n```").unwrap().contains("```\n```\n<!--"));
    }

    #[test]
    fn our_text_loads_no_files() {
        for (text, wanted) in [
            ("see @~/.ssh/id_x", "see @ ~/.ssh/id_x"),
            ("@docs/a.md", "@ docs/a.md"),
            ("(@a)", "(@ a)"),
            ("mail a@b.example", "mail a@b.example"),
            ("run `npm i @scope/x` or @y", "run `npm i @scope/x` or @ y"),
            ("it`s `@y`", "it`s `@ y`"),
            ("<a title=\"`\"> `@y`", "<a title=\"`\"> `@ y`"),
            ("\\` `@y`", "\\` `@ y`"),
            ("a ` b\n`@y`", "a ` b\n`@ y`"),
            ("a ` b\n\n`@y`", "a ` b\n\n`@y`"),
            ("```\n@y\n```\n@y", "```\n@y\n```\n@ y"),
            ("a @ b", "a @ b"),
        ] {
            assert_eq!(harmless(text), wanted, "{text}");
        }
    }

    proptest! {
        #[test]
        fn leaves_no_trace(
            before in "[a-z# é😀\r\n`-]{0,30}", after in "[a-z# é\r\n`-]{0,30}",
            one in "[a-z@`<!> é\r\n~-]{0,30}", two in "[a-z@`<!> é\r\n~-]{0,30}",
        ) {
            let with = set(&before, &one).unwrap();
            prop_assert_eq!(without(&with).unwrap(), before.as_str());
            // The person writes something below our part, then it changes.
            let below = format!("\n{after}");
            let more = [with, below.clone()].concat();
            let changed = set(&more, &two).unwrap();
            if !one.trim().is_empty() && !two.trim().is_empty() {
                prop_assert!(changed.starts_with(&before));
                prop_assert!(changed.ends_with(&below));
                prop_assert_eq!(set(&changed, &one).unwrap(), more.as_str());
            }
            prop_assert_eq!(set(&changed, &two).unwrap(), changed.as_str());
        }

        #[test]
        fn any_text_is_handled(text in "(<!-- mytopus:(start|end) ?-->|[ \n\r`~@a]){0,20}") {
            if let Ok(new) = set(&text, "x") {
                prop_assert_eq!(set(&new, "x").unwrap(), new.as_str());
                prop_assert!(without(&new).is_ok());
            }
            let _ = without(&set("", &text).unwrap()).unwrap();
        }
    }
}
