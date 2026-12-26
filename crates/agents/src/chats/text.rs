//! Cleans the text of a chat: takes out what neither the person nor the assistant wrote, and
//! shortens what is too long to be useful later.

use std::borrow::Cow;

use serde_json::Value;

/// Characters of a tool's output that are kept.
const OUTPUT: usize = 2_000;
/// Characters of a tool's input that are kept, in total and for each value in it.
const INPUT: usize = 1_000;
const INPUT_VALUE: usize = 300;
/// Characters of a title.
const TITLE: usize = 200;

/// Around the block that Mytopus itself writes into the agents' instruction files. Agents copy
/// those files into their chats, and what comes from the brain must not go back into it.
const BLOCK_START: &str = "<!-- mytopus:start";
const BLOCK_END: &str = "mytopus:end -->";

/// Text of a message, without the Mytopus block and without files written as text.
pub fn clean(text: &str) -> String {
    let mut kept = String::new();
    let mut rest = text;
    while let Some((before, block)) = rest.split_once(BLOCK_START) {
        let Some((_, after)) = block.split_once(BLOCK_END) else {
            break;
        };
        kept.push_str(before);
        rest = after;
    }
    kept.push_str(rest);
    without_data(&kept).trim().to_string()
}

/// What a tool returned, cleaned and cut to a fixed length. Agents cut long outputs themselves,
/// so here a Mytopus block may have lost its end. Then everything from its start on goes.
pub fn output(text: &str) -> String {
    let text = clean(text);
    let text = match text.split_once(BLOCK_START) {
        Some((before, _)) => before.trim_end(),
        None => &text,
    };
    shorten(text, OUTPUT)
}

/// A tool's input as a few readable lines instead of raw JSON.
pub fn input(value: &Value) -> String {
    let text = match value {
        Value::Null => String::new(),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            // Several agents store the input as JSON inside a text.
            Ok(Value::Object(fields)) => lines_of(&fields),
            _ => text.clone(),
        },
        Value::Object(fields) => lines_of(fields),
        other => one_value(other),
    };
    shorten(&clean(&text), INPUT)
}

fn lines_of(fields: &serde_json::Map<String, Value>) -> String {
    let lines: Vec<String> = fields
        .iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| format!("{name}: {}", shorten(&one_value(value), INPUT_VALUE)))
        .collect();
    lines.join("\n")
}

fn one_value(value: &Value) -> String {
    match value {
        Value::String(text) => clean(text),
        // A command is often a list of words.
        Value::Array(items) if items.iter().all(Value::is_string) => {
            let words: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
            clean(&words.join(" "))
        }
        other => clean(&other.to_string()),
    }
}

/// The readable part of what a tool returned: a text, a list of blocks, or an object with a text
/// in one of the usual places.
pub fn returned(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => match text.trim_start().starts_with('{') {
            true => match serde_json::from_str::<Value>(text) {
                Ok(object @ Value::Object(_)) => {
                    text_field(&object).unwrap_or_else(|| text.clone())
                }
                _ => text.clone(),
            },
            false => text.clone(),
        },
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(returned_block).collect();
            parts.join("\n")
        }
        object @ Value::Object(_) => text_field(object).unwrap_or_else(|| object.to_string()),
        other => other.to_string(),
    }
}

fn returned_block(block: &Value) -> Option<String> {
    match text_at(block, "/type") {
        Some("text" | "input_text" | "output_text") => {
            text_at(block, "/text").map(ToString::to_string)
        }
        Some(kind) if kind.contains("image") => Some("[picture]".to_string()),
        Some(kind) if kind.contains("encrypted") => None,
        Some("file" | "document" | "audio") => Some("[file]".to_string()),
        _ => Some(returned(block)).filter(|text| !text.is_empty()),
    }
}

fn text_field(object: &Value) -> Option<String> {
    let names = [
        "output", "stdout", "content", "contents", "text", "result", "message",
    ];
    names.iter().find_map(|name| match object.get(name)? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        blocks @ Value::Array(items) if items.iter().any(|item| item.get("type").is_some()) => {
            Some(returned(blocks))
        }
        _ => None,
    })
}

/// The text blocks of a message. Pictures, files, hidden reasoning and blocks of an unknown kind
/// are not among them.
pub fn blocks(content: &Value) -> Vec<&str> {
    match content {
        Value::String(text) => vec![text],
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text.as_str()),
                _ => match text_at(item, "/type")? {
                    "text" | "Text" | "input_text" | "output_text" => text_at(item, "/text"),
                    _ => None,
                },
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Stands in for a message that consists only of a picture or another file, so that the answer
/// to it still makes sense.
pub fn attachment(content: &Value) -> Option<&'static str> {
    let kinds: Vec<&str> = content
        .as_array()?
        .iter()
        .filter_map(|item| text_at(item, "/type"))
        .collect();
    if kinds.iter().any(|kind| kind.contains("image")) {
        Some("[picture]")
    } else if kinds
        .iter()
        .any(|kind| matches!(*kind, "file" | "document"))
    {
        Some("[file]")
    } else {
        None
    }
}

/// A title on one line, or nothing if the agent left it empty.
pub fn title(text: &str) -> Option<String> {
    let text = clean(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = words.join(" ");
    match line.char_indices().nth(TITLE) {
        Some((end, _)) => line.get(..end).map(|start| format!("{start}…")),
        None => Some(line).filter(|line| !line.is_empty()),
    }
}

/// Keeps the beginning and says how much is missing.
pub fn shorten(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => {
            let (kept, rest) = text.split_at(end);
            format!("{kept}\n{}", mark(rest.chars().count()))
        }
        None => text.to_string(),
    }
}

/// Keeps the beginning and the end and says how much is missing in between.
pub fn shorten_middle(text: &str, most: usize) -> String {
    let all = text.chars().count();
    if all <= most {
        return text.to_string();
    }
    let end = most / 4;
    let start: String = text.chars().take(most - end).collect();
    let rest: String = text.chars().skip(all - end).collect();
    format!("{start}\n{}\n{rest}", mark(all - most))
}

fn mark(missing: usize) -> String {
    format!("[shortened by Mytopus, {missing} characters left out]")
}

/// Takes out `<name>…</name>` blocks that an agent program put into the person's message. A tag
/// that is never closed stays: then the person most likely wrote about the tag.
pub fn without_tags(text: &str, names: &[&str]) -> String {
    let mut text = text.to_string();
    let mut lower = text.to_ascii_lowercase();
    for name in names {
        let mut kept = String::new();
        let mut from = 0;
        while let Some(tag) = Tag::find(&lower, name, from) {
            kept.push_str(text.get(from..tag.start).unwrap_or_default());
            from = tag.end;
        }
        if from > 0 {
            kept.push_str(text.get(from..).unwrap_or_default());
            text = kept;
            lower = text.to_ascii_lowercase();
        }
    }
    text.trim().to_string()
}

/// Some AI models write their hidden reasoning in front of the answer. Most agents take it out
/// themselves, but not all, and not for every model.
pub fn without_reasoning(text: &str) -> Cow<'_, str> {
    let names = ["think", "thinking", "reasoning", "reasoning_scratchpad"];
    let start = text.trim_start();
    let begins = |name: &&&str| {
        let rest = start.strip_prefix('<');
        let after = rest.and_then(|rest| rest.split_at_checked(name.len()));
        after.is_some_and(|(own, rest)| own.eq_ignore_ascii_case(name) && rest.starts_with('>'))
    };
    let Some(name) = names.iter().find(begins) else {
        return Cow::Borrowed(text);
    };
    let lower = start.to_ascii_lowercase();
    // Without an end, the answer was cut off before it began.
    let end = Tag::find(&lower, name, 0).map_or(start.len(), |tag| tag.end);
    Cow::Borrowed(start.get(end..).unwrap_or_default())
}

/// What stands inside `<name>…</name>`, for all such blocks, or `None` if there is no such block.
pub fn inside(text: &str, name: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(tag) = Tag::find(&lower, name, from) {
        found.push(text.get(tag.inner_start..tag.inner_end)?.trim());
        from = tag.end;
    }
    (!found.is_empty()).then(|| found.join("\n\n"))
}

/// Where one `<name>…</name>` block is, as byte positions.
struct Tag {
    start: usize,
    inner_start: usize,
    inner_end: usize,
    end: usize,
}

impl Tag {
    /// `text` must be in lower case, which does not move any byte position.
    ///
    /// Blocks can contain the same tag again, so openings and closings are counted. If they
    /// don't match up, the block reaches to the last closing tag, because it is better to lose
    /// a few words than to take the program's words for the person's.
    fn find(text: &str, name: &str, from: usize) -> Option<Self> {
        let (start, inner_start) = opening(text, name, from)?;
        let closing = format!("</{name}>");
        let next_closing = |from: usize| {
            let at = text.get(from..)?.find(&closing)?;
            Some(from + at)
        };
        let mut open = opening(text, name, inner_start);
        let mut close = next_closing(inner_start);
        let mut depth = 1_usize;
        let mut inner_end = None;
        while let Some(at) = close {
            if let Some((_, after)) = open.filter(|(start, _)| *start < at) {
                depth += 1;
                open = opening(text, name, after);
                continue;
            }
            depth -= 1;
            inner_end = Some(at);
            if depth == 0 {
                break;
            }
            close = next_closing(at + closing.len());
        }
        let inner_end = inner_end?;
        Some(Self {
            start,
            inner_start,
            inner_end,
            end: inner_end + closing.len(),
        })
    }
}

/// The next `<name>` or `<name attribute="…">`: where it starts and where it ends.
fn opening(text: &str, name: &str, from: usize) -> Option<(usize, usize)> {
    let wanted = format!("<{name}");
    let mut from = from;
    loop {
        let start = from + text.get(from..)?.find(&wanted)?;
        let after = start + wanted.len();
        let rest = text.get(after..)?;
        if rest.starts_with('>') {
            return Some((start, after + 1));
        }
        if rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            return Some((start, after + rest.find('>')? + 1));
        }
        from = after;
    }
}

/// Shortest run of letters and digits that can be taken for a file written as text (base64), and
/// the shortest one if the text before it says so.
const DATA: usize = 512;
const NAMED_DATA: usize = 64;

/// Replaces files written as text, such as pictures, by a short mark. They are of no use in a
/// memory and can be larger than the whole chat.
fn without_data(text: &str) -> Cow<'_, str> {
    if text.len() < NAMED_DATA {
        return Cow::Borrowed(text);
    }
    let mut kept = String::new();
    let mut copied = 0;
    let mut start = 0;
    let ends = text
        .bytes()
        .enumerate()
        .filter(|(_, byte)| !(byte.is_ascii_alphanumeric() || b"+/-_".contains(byte)))
        .map(|(at, _)| at)
        .chain([text.len()]);
    for end in ends {
        let run = text.get(start..end).unwrap_or_default();
        let named = run.len() >= NAMED_DATA
            && text
                .get(..start)
                .is_some_and(|before| before.ends_with(";base64,"));
        if named || is_data(run) {
            kept.push_str(text.get(copied..start).unwrap_or_default());
            kept.push_str("[file left out]");
            copied = end;
        }
        start = end + 1;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    kept.push_str(text.get(copied..).unwrap_or_default());
    Cow::Owned(kept)
}

/// Encoded data mixes capital letters, small letters and digits. A long line of the same letter
/// does not.
fn is_data(run: &str) -> bool {
    if run.len() < DATA {
        return false;
    }
    let mut seen = [false; 256];
    for byte in run.bytes() {
        seen[usize::from(byte)] = true;
    }
    let count =
        |range: std::ops::RangeInclusive<u8>| range.filter(|b| seen[usize::from(*b)]).count();
    count(b'A'..=b'Z') >= 8 && count(b'a'..=b'z') >= 8 && count(b'0'..=b'9') >= 4
}

/// A text at a JSON pointer such as `/message/role`.
pub fn text_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer)?.as_str()
}

/// Whether the field at a JSON pointer says `true`.
pub fn is_set(value: &Value, pointer: &str) -> bool {
    value.pointer(pointer).and_then(Value::as_bool) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_mytopus_block_is_taken_out() {
        let text = "before <!-- mytopus:start v1 -->\nsecret facts\n<!-- mytopus:end --> after";
        assert_eq!(clean(text), "before  after");
        let twice = "a<!-- mytopus:start -->x<!-- mytopus:end -->b<!-- mytopus:start -->y<!-- mytopus:end -->c";
        assert_eq!(clean(twice), "abc");
    }

    #[test]
    fn a_block_without_end_only_disappears_from_tool_output() {
        let text = "The block begins with <!-- mytopus:start and then come facts";
        assert_eq!(clean(text), text);
        assert_eq!(output(text), "The block begins with");
    }

    #[test]
    fn output_is_cut_to_2000_characters_and_says_so() {
        let short = "é".repeat(2_000);
        assert_eq!(output(&short), short);
        let long = output(&"é".repeat(2_005));
        assert!(long.starts_with(&short));
        assert!(long.ends_with("[shortened by Mytopus, 5 characters left out]"));
        assert_eq!(long.matches('é').count(), 2_000);
    }

    #[test]
    fn long_messages_keep_beginning_and_end() {
        let text = format!("start{}end", "x".repeat(1_000));
        let short = shorten_middle(&text, 100);
        assert!(short.starts_with("start"));
        assert!(short.ends_with("end"));
        assert!(short.contains("[shortened by Mytopus, 908 characters left out]"));
        assert_eq!(shorten_middle("مرحبا", 5), "مرحبا");
    }

    #[test]
    fn added_tags_are_taken_out() {
        let text = "<system-reminder>be nice</system-reminder>\nhello <b>you</b>\n<SYSTEM-Reminder a=\"1\">x</system-reminder>";
        assert_eq!(without_tags(text, &["system-reminder"]), "hello <b>you</b>");
    }

    #[test]
    fn a_tag_inside_the_same_tag_does_not_leave_a_rest() {
        let text = "<note>a<note>b</note>c</note>hello";
        assert_eq!(without_tags(text, &["note"]), "hello");
        let mentioned = "<note>the <note> tag</note>hello";
        assert_eq!(without_tags(mentioned, &["note"]), "hello");
    }

    #[test]
    fn a_tag_that_is_never_closed_was_written_by_the_person() {
        let text = "what does <system-reminder> mean?";
        assert_eq!(without_tags(text, &["system-reminder"]), text);
        assert_eq!(
            without_tags("a <notes>b</notes>", &["note"]),
            "a <notes>b</notes>"
        );
    }

    #[test]
    fn many_open_tags_do_not_take_forever() {
        let text = format!("{}{}", "<note>".repeat(200_000), "</note>".repeat(100_000));
        assert_eq!(without_tags(&text, &["note"]), "");
    }

    #[test]
    fn reasoning_in_front_of_an_answer_is_taken_out() {
        let cases = [
            ("<think>\nhm\n</think>\n\nYes", "\n\nYes"),
            (" <Thinking>hm</thinking>Yes", "Yes"),
            ("<think>cut off", ""),
            (
                "Use <think>…</think> for that",
                "Use <think>…</think> for that",
            ),
            ("<thinker>a</thinker>", "<thinker>a</thinker>"),
            ("<", "<"),
        ];
        for (text, wanted) in cases {
            assert_eq!(without_reasoning(text), wanted, "{text}");
        }
    }

    #[test]
    fn text_inside_tags_is_found() {
        assert_eq!(
            inside("x<q>\n one </q>y<q>two</q>", "q").as_deref(),
            Some("one\n\ntwo")
        );
        assert_eq!(inside("<q>one", "q"), None);
        assert_eq!(inside("İ<Q>ü</Q>", "q").as_deref(), Some("ü"));
    }

    #[test]
    fn files_written_as_text_are_left_out() {
        let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let data: String = (0..2_000_usize)
            .map(|n| char::from(letters[n * n * 31 % 61]))
            .collect();
        let picture = format!("look: ![x](data:image/png;base64,{data}==) nice");
        assert_eq!(
            clean(&picture),
            "look: ![x](data:image/png;base64,[file left out]==) nice"
        );
        assert_eq!(clean(&format!("a {data} b")), "a [file left out] b");
        let same = "a".repeat(5_000);
        assert_eq!(clean(&same), same);
        let words = "Short words 123 and /some/path/to-a_file.rs ".repeat(100);
        assert_eq!(clean(&words), words.trim());
    }

    #[test]
    fn input_is_readable() {
        let value = json!({"command": ["bash", "-lc", "ls"], "timeout": 5, "none": null, "more": {"a": [1]}});
        assert_eq!(
            input(&value),
            "command: bash -lc ls\ntimeout: 5\nmore: {\"a\":[1]}"
        );
        assert_eq!(input(&json!("{\"path\":\"a.txt\"}")), "path: a.txt");
        assert_eq!(input(&json!("*** Begin Patch")), "*** Begin Patch");
        assert_eq!(input(&Value::Null), "");
        let big = input(&json!({"content": "z".repeat(900), "path": "b"}));
        assert!(big.contains("600 characters left out"));
        assert!(big.ends_with("path: b"));
    }

    #[test]
    fn returned_text_is_found_in_its_usual_places() {
        assert_eq!(returned(&json!("plain")), "plain");
        assert_eq!(
            returned(&json!("{\"output\":\"inner\",\"metadata\":{}}")),
            "inner"
        );
        assert_eq!(returned(&json!("{not json")), "{not json");
        assert_eq!(
            returned(
                &json!([{"type":"text","text":"a"},{"type":"input_image","image_url":"data:…"},{"type":"encrypted_content","data":"zz"}])
            ),
            "a\n[picture]"
        );
        assert_eq!(
            returned(&json!({"content":[{"type":"text","text":"b"}]})),
            "b"
        );
        assert_eq!(returned(&json!({"a":1})), "{\"a\":1}");
    }

    #[test]
    fn hidden_reasoning_is_not_a_text_block() {
        let content = json!([{"type":"thinking","thinking":"no"},{"type":"reasoning","text":"no"},{"type":"text","text":"yes"}, 5]);
        assert_eq!(blocks(&content), ["yes"]);
        assert_eq!(
            attachment(&json!([{"type":"image","source":{}}])),
            Some("[picture]")
        );
        assert_eq!(attachment(&json!("text")), None);
    }

    #[test]
    fn titles_fit_on_one_line() {
        assert_eq!(title("  a\n b\t c ").as_deref(), Some("a b c"));
        assert_eq!(title(" \n "), None);
        assert_eq!(
            title(&"ab ".repeat(200)).map(|t| t.chars().count()),
            Some(201)
        );
    }
}
