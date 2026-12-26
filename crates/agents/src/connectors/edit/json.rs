//! JSON, with or without comments.
//!
//! `jsonc-parser` tells us where everything stands. Its own editing functions are not used: they
//! reformat the neighbourhood of a change (one-line objects, empty lines), and we promised to
//! leave everything else as it is.

use std::borrow::Cow;
use std::ops::Range;

use jsonc_parser::ast;
use jsonc_parser::common::Ranged;
use jsonc_parser::{CollectOptions, CommentCollectionStrategy, ParseOptions, parse_to_ast};
use serde_json::Value;

use super::tree::Pair;
use super::{Edit, Node, Step, What, indent_at, line_end, splice};

/// Reads a text. `None` means that it holds nothing but spaces.
pub(crate) fn read(text: &str, comments: bool) -> Edit<Option<Node>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let text = whole_characters(text);
    if !comments {
        // Programs that expect plain JSON are strict, so we must not be more generous than them.
        serde_json::from_str::<Value>(&text)
            .map_err(|error| format!("line {} can't be read", error.line()))?;
    }
    let options = ParseOptions {
        allow_comments: comments,
        allow_trailing_commas: comments,
        allow_loose_object_property_names: false,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    };
    let collect = CollectOptions {
        comments: CommentCollectionStrategy::Off,
        tokens: false,
    };
    let parsed = parse_to_ast(&text, &collect, &options)
        .map_err(|error| format!("line {} can't be read", error.line_display()))?;
    match parsed.value {
        Some(value) => Ok(Some(node(&value))),
        None => Err("it holds only comments".into()),
    }
}

/// JavaScript programs sometimes cut a text in the middle of an emoji and save the half of it.
/// They can read that again, our parser can't. Each half is swapped for a replacement character
/// of the same length, only for reading, so all positions stay right.
fn whole_characters(text: &str) -> Cow<'_, str> {
    const REPLACEMENT: &str = "\\ufffd";
    let unit = |at: usize| -> Option<u32> {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u32::from_str_radix(digits, 16).ok()
    };
    let mut fixed = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(next) = text.get(at..).and_then(|rest| rest.find('\\')) {
        at += next;
        let half = match (unit(at), unit(at + 6)) {
            (Some(0xd800..=0xdbff), Some(0xdc00..=0xdfff)) => {
                at += 12;
                continue;
            }
            (Some(0xd800..=0xdfff), _) => true,
            _ => false,
        };
        if half {
            fixed.push_str(text.get(copied..at).unwrap_or_default());
            fixed.push_str(REPLACEMENT);
            at += REPLACEMENT.len();
            copied = at;
        } else {
            // Skip the character after the backslash, it may be another backslash.
            let escaped = text.get(at + 1..).and_then(|rest| rest.chars().next());
            at += 1 + escaped.map_or(0, char::len_utf8);
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    fixed.push_str(text.get(copied..).unwrap_or_default());
    Cow::Owned(fixed)
}

fn node(value: &ast::Value) -> Node {
    let range = value.range();
    let what = match value {
        ast::Value::StringLit(text) => What::Text(text.value.to_string()),
        ast::Value::NumberLit(number) => What::Plain(number.value.to_string()),
        ast::Value::BooleanLit(yes) => What::Plain(yes.value.to_string()),
        ast::Value::NullKeyword(_) => What::Plain("null".into()),
        ast::Value::Array(array) => What::List(array.elements.iter().map(node).collect()),
        ast::Value::Object(object) => What::Map(
            object
                .properties
                .iter()
                .map(|property| {
                    let name = property.name.range();
                    Pair {
                        name: property.name.as_str().to_owned(),
                        name_at: name.start..name.end,
                        value: node(&property.value),
                    }
                })
                .collect(),
        ),
    };
    Node::new(range.start..range.end, what)
}

/// Adds `value` at `path`, of which the first `known` steps exist, as the last entry there.
pub(crate) fn add(
    text: &str,
    root: Option<&Node>,
    path: &[Step],
    known: usize,
    value: &Value,
) -> Edit<String> {
    let (known_path, new_path) = path.split_at_checked(known).unwrap_or((path, &[]));
    let Some((first, rest)) = new_path.split_first() else {
        return Err("the new entry has no place".into());
    };
    let value = wrap(rest, value);
    let style = Style::of(text, root);
    let Some(root) = root else {
        // An empty file. What is in it (spaces) stays in front.
        let all = wrap(&[*first], &value);
        let mut new = text.to_owned();
        write_value(&all, Some(&style), "", &mut new);
        new.push_str(style.line_end);
        return Ok(new);
    };
    let container = root
        .get(known_path)?
        .ok_or("the place for the new entry is missing")?;
    match (first, &container.what) {
        (Step::Key(_), What::Map(_)) | (Step::Item(_), What::List(_)) => {}
        _ => return Err("the place for the new entry holds something else".into()),
    }
    let name = match first {
        Step::Key(name) => Some(*name),
        Step::Item(_) => None,
    };
    let inside = inside(container);
    let parts = container.parts();
    let outer = indent_at(text, container.at.start);

    let Some(last) = parts.last() else {
        let gap = Gap::of(text, inside.clone());
        let on_lines = style.on_lines;
        let deeper = [outer, style.step.as_str()].concat();
        let item = item(name, &value, on_lines.then_some(&style), &deeper);
        return match gap.comment {
            // Behind the last comment. The spaces after it stay in front of the bracket.
            Some(comment) => {
                let breaks = text.get(inside).unwrap_or_default().contains('\n');
                let space = if breaks {
                    [style.line_end, &deeper].concat()
                } else {
                    " ".to_owned()
                };
                splice(text, comment.end..comment.end, &[space, item].concat())
            }
            // The old spaces go behind our entry, so that they can be given back.
            None if on_lines => {
                let new = [style.line_end, &deeper, &item].concat();
                let end = [style.line_end, outer].concat();
                let text = splice(text, inside.end..inside.end, &end)?;
                splice(&text, inside.start..inside.start, &new)
            }
            None => splice(text, inside.start..inside.start, &item),
        };
    };

    let on_lines = has_line_breaks(text, &inside, &parts);
    let indent = if on_lines {
        parts
            .iter()
            .rev()
            .find(|part| starts_its_line(text, part.start))
            .map_or_else(
                || [outer, style.step.as_str()].concat(),
                |part| indent_at(text, part.start).to_owned(),
            )
    } else {
        String::new()
    };
    let space = if on_lines {
        [style.line_end, &indent].concat()
    } else {
        " ".to_owned()
    };
    let item = item(name, &value, on_lines.then_some(&style), &indent);
    let gap = Gap::of(text, last.end..inside.end);
    let comment = gap.comment.map_or(last.end, |comment| comment.end);
    match gap.comma {
        // The list ends with a comma, so our entry gets one too.
        Some(comma) => {
            let at = comment.max(comma + 1);
            splice(text, at..at, &[&space, &item, ","].concat())
        }
        None => {
            let text = splice(text, comment..comment, &[space, item].concat())?;
            splice(&text, last.end..last.end, ",")
        }
    }
}

/// Puts another value in the place of an existing one.
pub(crate) fn replace(text: &str, root: &Node, path: &[Step], value: &Value) -> Edit<String> {
    let old = root.get(path)?.ok_or("the entry is missing")?;
    let style = Style::of(text, Some(root));
    let mut new = String::new();
    let lines = style.on_lines.then_some(&style);
    write_value(value, lines, indent_at(text, old.at.start), &mut new);
    splice(text, old.at.clone(), &new)
}

/// Takes the entry at `path` out. After [`add`] this gives back exactly the old text.
pub(crate) fn cut(text: &str, root: &Node, path: &[Step]) -> Edit<String> {
    let missing = || "the entry is missing".to_owned();
    let (last, parents) = path.split_last().ok_or_else(missing)?;
    let container = root.get(parents)?.ok_or_else(missing)?;
    let index = container.position(*last).ok_or_else(missing)?;
    let parts = container.parts();
    let inside = inside(container);
    let item = parts.get(index).ok_or_else(missing)?.clone();
    let before = match index.checked_sub(1).and_then(|i| parts.get(i)) {
        Some(part) => part.end,
        None => inside.start,
    };
    let after = parts.get(index + 1).map_or(inside.end, |part| part.start);
    let gap_before = Gap::of(text, before..item.start);
    let gap_after = Gap::of(text, item.end..after);

    // The spaces in front of the entry go with it, unless they end a `//` comment.
    let comment = gap_before.comment;
    let mut start = before
        .max(gap_before.comma.map_or(0, |comma| comma + 1))
        .max(comment.map_or(0, |comment| comment.end));
    let ends_a_comment = comment.is_some_and(|comment| comment.to_line_end && comment.end == start);
    let rest = text.get(item.end..).unwrap_or_default();
    let rest = rest.strip_prefix(',').unwrap_or(rest);
    if ends_a_comment && !rest.starts_with(['\n', '\r']) {
        start = item.start;
    }

    if parts.len() == 1 && gap_before.comment.is_none() && gap_after.comment.is_none() {
        let from = gap_after.comma.map_or(item.end, |comma| comma + 1);
        let spaces = text.get(from..inside.end).unwrap_or_default();
        let old = spaces.rfind('\n').map_or(spaces, |end| {
            let old = spaces.get(..end).unwrap_or_default();
            old.strip_suffix('\r').unwrap_or(old)
        });
        return splice(text, inside.start..inside.end, old);
    }
    match (gap_after.comma, gap_before.comma) {
        (Some(comma), _) => {
            let text = splice(text, comma..comma + 1, "")?;
            splice(&text, start..item.end, "")
        }
        (None, Some(comma)) => {
            let text = splice(text, start..item.end, "")?;
            splice(&text, comma..comma + 1, "")
        }
        (None, None) => splice(text, start..item.end, ""),
    }
}

/// `value` inside the sections and lists that `path` names.
pub(super) fn wrap(path: &[Step], value: &Value) -> Value {
    path.iter()
        .rev()
        .fold(value.clone(), |inner, step| match step {
            Step::Key(key) => Value::Object(std::iter::once(((*key).to_owned(), inner)).collect()),
            Step::Item(_) => Value::Array(vec![inner]),
        })
}

fn inside(container: &Node) -> Range<usize> {
    let end = container.at.end.saturating_sub(1);
    (container.at.start + 1).min(end)..end
}

fn starts_its_line(text: &str, at: usize) -> bool {
    text.get(super::line_start(text, at)..at)
        .is_some_and(|lead| lead.trim().is_empty())
        && super::line_start(text, at) > 0
}

/// Whether the entries of a list or section stand on lines of their own.
fn has_line_breaks(text: &str, inside: &Range<usize>, parts: &[Range<usize>]) -> bool {
    let mut from = inside.start;
    for part in parts {
        if text
            .get(from..part.start)
            .is_some_and(|gap| gap.contains('\n'))
        {
            return true;
        }
        from = part.end;
    }
    text.get(from..inside.end)
        .is_some_and(|gap| gap.contains('\n'))
}

#[derive(Debug, Clone, Copy)]
struct Comment {
    end: usize,
    /// A `//` comment, which needs a line break after it.
    to_line_end: bool,
}

/// What stands between two entries: spaces, comments and at most one comma.
#[derive(Debug, Default)]
struct Gap {
    comma: Option<usize>,
    /// The last comment.
    comment: Option<Comment>,
}

impl Gap {
    fn of(text: &str, place: Range<usize>) -> Self {
        let mut gap = Self::default();
        let mut at = place.start;
        while let Some(rest) = text.get(at..place.end).filter(|rest| !rest.is_empty()) {
            let length = if rest.starts_with("//") {
                rest.find(['\n', '\r']).unwrap_or(rest.len())
            } else if let Some(comment) = rest.strip_prefix("/*") {
                comment.find("*/").map_or(rest.len(), |end| end + 4)
            } else {
                rest.chars().next().map_or(1, char::len_utf8)
            };
            if rest.starts_with(',') {
                gap.comma = Some(at);
            } else if rest.starts_with('/') {
                gap.comment = Some(Comment {
                    end: at + length,
                    to_line_end: rest.starts_with("//"),
                });
            }
            at += length;
        }
        gap
    }
}

/// How the file is laid out.
struct Style {
    line_end: &'static str,
    /// One level of indentation.
    step: String,
    /// Whether the file uses more than one line at all.
    on_lines: bool,
}

impl Style {
    fn of(text: &str, root: Option<&Node>) -> Self {
        let first = root.and_then(|root| root.parts().first().cloned());
        let step = first
            .filter(|part| starts_its_line(text, part.start))
            .map(|part| indent_at(text, part.start))
            .filter(|indent| !indent.is_empty())
            .unwrap_or("  ");
        Self {
            line_end: line_end(text),
            step: step.to_owned(),
            on_lines: root.is_none() || text.contains('\n'),
        }
    }
}

fn item(name: Option<&str>, value: &Value, lines: Option<&Style>, indent: &str) -> String {
    let mut out = String::new();
    if let Some(name) = name {
        out.push_str(&quote(name));
        out.push_str(": ");
    }
    write_value(value, lines, indent, &mut out);
    out
}

fn quote(text: &str) -> String {
    Value::from(text).to_string()
}

/// Writes a value. With `lines`, sections and lists of sections get a line for each entry.
fn write_value(value: &Value, lines: Option<&Style>, indent: &str, out: &mut String) {
    let entries: Vec<(Option<&String>, &Value)> = match value {
        Value::Object(map) => map
            .iter()
            .map(|(name, value)| (Some(name), value))
            .collect(),
        Value::Array(items) => items.iter().map(|value| (None, value)).collect(),
        simple => {
            out.push_str(&simple.to_string());
            return;
        }
    };
    let (open, close) = if value.is_object() {
        ('{', '}')
    } else {
        ('[', ']')
    };
    let lines = lines.filter(|_| {
        !entries.is_empty() && (value.is_object() || entries.iter().any(|(_, v)| v.is_object()))
    });
    out.push(open);
    let deeper = lines.map(|style| [indent, style.step.as_str()].concat());
    for (index, (name, value)) in entries.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        match (lines, &deeper) {
            (Some(style), Some(deeper)) => {
                out.push_str(style.line_end);
                out.push_str(deeper);
            }
            _ if index > 0 => out.push(' '),
            _ => {}
        }
        if let Some(name) = name {
            out.push_str(&quote(name));
            out.push_str(": ");
        }
        write_value(value, lines, deeper.as_deref().unwrap_or(indent), out);
    }
    if let Some(style) = lines {
        out.push_str(style.line_end);
        out.push_str(indent);
    }
    out.push(close);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn tree(text: &str) -> Node {
        read(text, true).unwrap().unwrap()
    }

    fn put(text: &str, path: &[Step], known: usize, value: &Value) -> String {
        let root = read(text, true).unwrap();
        add(text, root.as_ref(), path, known, value).unwrap()
    }

    const PATH: [Step; 2] = [Step::Key("mcpServers"), Step::Key("mytopus")];

    #[test]
    fn adds_a_section_in_the_style_of_the_file() {
        let text = "{\r\n\t\"a\": 1 // one\r\n}\r\n";
        let new = put(text, &PATH, 0, &json!({"command": "x", "args": ["a", "b"]}));
        assert_eq!(
            new,
            "{\r\n\t\"a\": 1, // one\r\n\t\"mcpServers\": {\r\n\t\t\"mytopus\": {\r\n\t\t\t\"command\": \"x\",\r\n\t\t\t\"args\": [\"a\", \"b\"]\r\n\t\t}\r\n\t}\r\n}\r\n"
        );
        assert_eq!(cut(&new, &tree(&new), &PATH[..1]).unwrap(), text);
    }

    #[test]
    fn stays_on_one_line_where_the_file_does() {
        let text = r#"{"a":1}"#;
        let new = put(text, &PATH, 0, &json!({"args": []}));
        assert_eq!(new, r#"{"a":1, "mcpServers": {"mytopus": {"args": []}}}"#);
        assert_eq!(cut(&new, &tree(&new), &PATH[..1]).unwrap(), text);
    }

    #[test]
    fn a_new_file_is_easy_to_read() {
        assert_eq!(
            put("", &PATH, 0, &json!({"command": "x"})),
            "{\n  \"mcpServers\": {\n    \"mytopus\": {\n      \"command\": \"x\"\n    }\n  }\n}\n"
        );
    }

    #[test]
    fn plain_json_is_strict() {
        for text in [
            "{\"a\": 1,}",
            "{// x\n}",
            "{'a': 1}",
            "{a: 1}",
            "{\"a\": 1} 2",
            "{\"a\"",
        ] {
            assert!(read(text, false).is_err(), "{text}");
        }
        assert!(read("{\"a\": 1,} // x", true).is_ok());
        assert!(read("// x", true).is_err());
        assert!(read(" \n", false).unwrap().is_none());
    }

    #[test]
    fn half_an_emoji_is_no_problem() {
        let text =
            r#"{"a": "cut \ud83d", "b": "\ud83d\ude00", "c": "\\ud83d", "d": "\udc00\ud83d"}"#;
        let node = read(text, false).unwrap().unwrap();
        assert_eq!(
            node.value(),
            json!({"a": "cut \u{fffd}", "b": "\u{1f600}", "c": "\\ud83d", "d": "\u{fffd}\u{fffd}"})
        );
        let new = put(text, &PATH[..1], 0, &json!({}));
        assert!(new.starts_with(r#"{"a": "cut \ud83d", "b": "\ud83d\ude00", "c": "\\ud83d","#));
    }

    #[test]
    fn errors_never_show_the_content() {
        let error = read("{\"key\": \"\\uzzzz-content\"}", true).unwrap_err();
        assert_eq!(error, "line 1 can't be read");
    }

    #[test]
    fn deep_nesting_is_refused_without_a_crash() {
        assert!(read(&"[".repeat(100_000), true).is_err());
        assert!(read(&"[".repeat(100_000), false).is_err());
    }

    /// Spaces and comments as people write them. A `//` comment always ends with a line break.
    fn trivia() -> impl Strategy<Value = String> {
        prop_oneof![
            3 => "[ \t]{0,3}",
            3 => "\n[ \t]{0,4}",
            1 => "\r\n[ \t]{0,4}",
            1 => " ?/\\*[a-z,{}\" ]{0,6}\\*/ ?",
            1 => " ?//[a-z,{}\"/ ]{0,6}\r?\n[ ]{0,3}",
        ]
    }

    fn json_text() -> impl Strategy<Value = String> {
        let word = prop_oneof!["1", "true", "\"[a-c é😀,:]{0,4}\"", "-2\\.5e3", "null"];
        word.prop_recursive(3, 24, 4, |inner| {
            let item = (trivia(), inner.clone(), trivia()).prop_map(|(a, v, b)| [a, v, b].concat());
            let pair = (trivia(), "[a-z]{1,4}", trivia(), inner, trivia())
                .prop_map(|(a, name, b, v, c)| format!("{a}\"{name}\"{b}:{v}{c}"));
            prop_oneof![
                (prop::collection::vec(item, 0..4), any::<bool>(), trivia()).prop_map(
                    |(items, comma, end)| {
                        let comma = if comma && !items.is_empty() { "," } else { "" };
                        format!("[{}{comma}{end}]", items.join(","))
                    }
                ),
                (prop::collection::vec(pair, 0..4), any::<bool>(), trivia()).prop_map(
                    |(pairs, comma, end)| {
                        let comma = if comma && !pairs.is_empty() { "," } else { "" };
                        format!("{{{}{comma}{end}}}", pairs.join(","))
                    }
                ),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]

        /// Whatever stands around it: our entry arrives, nothing else changes, and taking it out
        /// again gives back every byte.
        #[test]
        fn adding_and_removing_leaves_no_trace(
            inner in json_text(), a in trivia(), b in trivia(), c in trivia(), end in trivia(),
            comma in any::<bool>(), list in any::<bool>(),
        ) {
            let comma = if comma { "," } else { "" };
            let text = if list {
                format!("{a}[{b}{inner}{c}{comma}{end}]{a}")
            } else {
                format!("{a}{{{b}\"own\"{c}:{inner}{c}{comma}{end}}}{a}")
            };
            let old = tree(&text);
            let steps: Vec<Step> = if list {
                vec![Step::Item(1)]
            } else {
                vec![Step::Key("m-1"), Step::Key("m-2")]
            };
            let value = json!({"command": "C:\\x y\\é.exe", "args": ["a"], "on": true});
            let new = put(&text, &steps, 0, &value);
            let read = tree(&new);
            prop_assert_eq!(read.get(&steps).unwrap().unwrap().value(), value);
            prop_assert!(read.without(&steps[..1]).same(&old));
            prop_assert_eq!(cut(&new, &tree(&new), &steps[..1]).unwrap(), text);
        }

        /// The same for every section inside of the file, also empty ones.
        #[test]
        fn works_in_nested_sections(text in json_text()) {
            let old = tree(&text);
            let mut places = Vec::new();
            containers(&old, &mut Vec::new(), &mut places);
            for (keys, map, length) in places {
                let mut steps: Vec<Step> = keys.iter().map(|k| match k {
                    Ok(name) => Step::Key(name),
                    Err(index) => Step::Item(*index),
                }).collect();
                if old.get(&steps).is_err() {
                    continue; // the same name twice
                }
                let known = steps.len();
                steps.push(if map { Step::Key("M") } else { Step::Item(length) });
                let new = put(&text, &steps, known, &json!({"x": ["y"]}));
                let read = tree(&new);
                prop_assert_eq!(read.get(&steps).unwrap().unwrap().value(), json!({"x": ["y"]}));
                prop_assert!(read.clone().without(&steps).same(&old));
                prop_assert_eq!(&cut(&new, &read, &steps).unwrap(), &text);

                let other = replace(&new, &read, &steps, &json!([1, "é"])).unwrap();
                let read = tree(&other);
                prop_assert_eq!(read.get(&steps).unwrap().unwrap().value(), json!([1, "é"]));
                prop_assert!(read.without(&steps).same(&old));
            }
        }

        #[test]
        fn removing_any_entry_keeps_the_others(text in json_text()) {
            let old = tree(&text);
            let mut places = Vec::new();
            containers(&old, &mut Vec::new(), &mut places);
            for (keys, map, length) in places {
                let base: Vec<Step> = keys.iter().map(|k| match k {
                    Ok(name) => Step::Key(name),
                    Err(index) => Step::Item(*index),
                }).collect();
                let Ok(Some(container)) = old.get(&base) else { continue };
                for index in 0..length {
                    let mut steps = base.clone();
                    steps.push(match &container.what {
                        What::Map(pairs) if map => Step::Key(&pairs[index].name),
                        _ => Step::Item(index),
                    });
                    if old.get(&steps).is_err() {
                        continue;
                    }
                    let new = cut(&text, &old, &steps).unwrap();
                    prop_assert!(tree(&new).same(&old.clone().without(&steps)), "{} -> {}", text, new);
                }
            }
        }

        #[test]
        fn any_text_is_read_or_refused(text in "[\\[\\]{}\":,/*\\\\ud83 \n\r\u{0}é😀-]{0,40}") {
            for comments in [true, false] {
                if let Ok(Some(root)) = read(&text, comments) {
                    let _ = add(&text, Some(&root), &PATH, 0, &json!(1));
                }
            }
        }
    }

    type Place = (Vec<Result<String, usize>>, bool, usize);

    fn containers(node: &Node, path: &mut Vec<Result<String, usize>>, out: &mut Vec<Place>) {
        match &node.what {
            What::Map(pairs) => {
                out.push((path.clone(), true, pairs.len()));
                for pair in pairs {
                    path.push(Ok(pair.name.clone()));
                    containers(&pair.value, path, out);
                    path.pop();
                }
            }
            What::List(items) => {
                out.push((path.clone(), false, items.len()));
                for (index, item) in items.iter().enumerate() {
                    path.push(Err(index));
                    containers(item, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}
