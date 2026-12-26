//! YAML, for Hermes and dsh.
//!
//! No library can edit YAML and keep its comments. So we add and remove whole lines (or one entry
//! inside of brackets) ourselves, with positions from `saphyr-parser`. The caller reads the
//! result again and refuses it if anything else than our entry is different.

use std::ops::Range;

use saphyr_parser::{Event, Parser, ScalarStyle, ScanError, Span, Tag};
use serde_json::Value;

use super::json::wrap;
use super::tree::Pair;
use super::{
    Edit, Node, Step, What, indent_at, line_end, line_start, line_stop, quote, splice, take_lines,
};

/// Settings files are small. The parser needs a lot of memory for each character.
const LARGEST: usize = 2 * 1024 * 1024;
const DEEPEST: usize = 100;

/// Reads a text. `None` means that it holds nothing but spaces and comments.
pub(crate) fn read(text: &str) -> Edit<Option<Node>> {
    if text.len() > LARGEST {
        return Err(format!("it is larger than {} MB", LARGEST / 1024 / 1024));
    }
    let starts = text.char_indices().map(|(at, _)| at).chain([text.len()]);
    let mut reader = Reader {
        events: Parser::new_from_str(text),
        text,
        starts: starts.collect(),
    };
    let mut root = None;
    loop {
        match reader.next()? {
            (Event::StreamEnd, _) => return Ok(root),
            (Event::DocumentStart(_), _) if root.is_some() => {
                return Err("it holds more than one document".into());
            }
            (Event::StreamStart | Event::DocumentStart(_) | Event::DocumentEnd, _) => {}
            (event, at) => root = Some(reader.node(event, at, 0)?),
        }
    }
}

struct Reader<'a, Events> {
    events: Events,
    text: &'a str,
    /// The parser counts characters, we count bytes: where each character starts.
    starts: Vec<usize>,
}

impl<'a, Events> Reader<'a, Events>
where
    Events: Iterator<Item = Result<(Event<'a>, Span), ScanError>>,
{
    fn next(&mut self) -> Edit<(Event<'a>, Range<usize>)> {
        match self.events.next() {
            Some(Ok((event, span))) => {
                let byte = |at: usize| self.starts.get(at).copied().unwrap_or(self.text.len());
                Ok((event, byte(span.start.index())..byte(span.end.index())))
            }
            Some(Err(error)) => Err(format!("line {} can't be read", error.marker().line())),
            None => Err("it ends too early".into()),
        }
    }

    fn node(&mut self, event: Event<'a>, at: Range<usize>, depth: usize) -> Edit<Node> {
        if depth > DEEPEST {
            return Err("it is nested too deeply".into());
        }
        let words = self.text.get(at.clone()).unwrap_or_default().trim_end();
        let trimmed = at.start..at.start + words.len();
        let mut node = match &event {
            Event::Scalar(text, ScalarStyle::Plain, ..) => {
                Node::new(trimmed, What::Plain(text.to_string()))
            }
            Event::Scalar(text, ..) => Node::new(trimmed, What::Text(text.to_string())),
            Event::Alias(_) => Node::new(trimmed, What::Plain(String::new())),
            Event::SequenceStart(..) | Event::MappingStart(..) => {
                // In brackets, or as lines. Lines start behind the marks, at the first entry.
                let brackets = words.ends_with(['[', '{']);
                let start = if brackets { trimmed.end - 1 } else { at.end };
                let what = if matches!(event, Event::MappingStart(..)) {
                    What::Map(self.pairs(depth)?)
                } else {
                    What::List(self.items(depth)?)
                };
                let mut node = Node::new(start..start, what);
                let last = node.parts().last().map_or(start, |part| part.end);
                node.at.end = if brackets {
                    self.closing_bracket(last.max(start + 1))?
                } else {
                    last
                };
                node
            }
            _ => return Err("it is not complete".into()),
        };
        node.marks = marks(&event);
        Ok(node)
    }

    fn items(&mut self, depth: usize) -> Edit<Vec<Node>> {
        let mut items = Vec::new();
        loop {
            match self.next()? {
                (Event::SequenceEnd, _) => return Ok(items),
                (event, at) => items.push(self.node(event, at, depth + 1)?),
            }
        }
    }

    fn pairs(&mut self, depth: usize) -> Edit<Vec<Pair>> {
        let mut pairs = Vec::new();
        loop {
            let (event, at) = self.next()?;
            if matches!(event, Event::MappingEnd) {
                return Ok(pairs);
            }
            let name = self.node(event, at, depth + 1)?;
            let text = match name.what {
                What::Text(text) | What::Plain(text) if name.marks.is_empty() => text,
                _ => return Err("it uses names that Mytopus does not understand".into()),
            };
            let (event, at) = self.next()?;
            let mut value = self.node(event, at, depth + 1)?;
            // An entry without a value has no place of its own.
            if value.is_blank() {
                value.at = name.at.end..name.at.end;
            }
            pairs.push(Pair {
                name: text,
                name_at: name.at,
                value,
            });
        }
    }

    /// The end of the bracket that closes a list or section. Only spaces, commas, comments and
    /// the colon of an entry without a value can stand in front of it.
    fn closing_bracket(&self, from: usize) -> Edit<usize> {
        let mut at = from;
        while let Some(rest) = self.text.get(at..).filter(|rest| !rest.is_empty()) {
            match rest.chars().next() {
                Some(']' | '}') => return Ok(at + 1),
                Some('#') => at += rest.find('\n').unwrap_or(rest.len()),
                Some(c) if c.is_whitespace() || matches!(c, ',' | ':') => at += c.len_utf8(),
                _ => break,
            }
        }
        Err("it uses a form that Mytopus does not understand".into())
    }
}

/// Everything about a value that is not its content.
fn marks(event: &Event) -> String {
    let (anchor, tag): (usize, Option<&Tag>) = match event {
        Event::Alias(target) => return format!("*{target}"),
        Event::Scalar(_, _, anchor, tag) => (*anchor, tag.as_deref()),
        Event::SequenceStart(anchor, tag) | Event::MappingStart(anchor, tag) => {
            (*anchor, tag.as_deref())
        }
        _ => (0, None),
    };
    let mut marks = String::new();
    if anchor > 0 {
        marks.push_str(&format!("&{anchor}"));
    }
    if let Some(tag) = tag {
        marks.push_str(&format!("!{}!{}", tag.handle, tag.suffix));
    }
    marks
}

/// Adds `value` at `path`, of which the first `known` steps exist.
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
    let name = match first {
        Step::Key(name) => Some(*name),
        Step::Item(_) => None,
    };
    let line_end = line_end(text);
    let container = match root {
        Some(root) => root
            .get(known_path)?
            .ok_or("the place for the new entry is missing")?,
        None => &Node::new(0..0, What::Plain(String::new())),
    };
    let fits = match (&container.what, first) {
        (What::Map(_), Step::Key(_)) | (What::List(_), Step::Item(_)) => true,
        _ => container.is_blank(),
    };
    if !fits {
        return Err("the place for the new entry holds something else".into());
    }

    if in_brackets(text, container) {
        let mut entry = String::new();
        if let Some(name) = name {
            entry.push_str(&format!("{}: ", quote(name)));
        }
        entry.push_str(&flow(&value));
        // The order of a list counts, so a new item goes behind the last one.
        if let (Step::Item(_), Some(last)) = (first, container.parts().last()) {
            return splice(text, last.end..last.end, &format!(", {entry}"));
        }
        if !container.is_empty() {
            entry.push_str(", ");
        }
        let at = container.at.start + 1;
        return splice(text, at..at, &entry);
    }

    let mut lines = Vec::new();
    let Some((last, parents)) = known_path.split_last() else {
        // At the top of the file: as the last entry.
        let indent = if container.is_blank() {
            ""
        } else {
            indent_at(text, container.at.start)
        };
        block(name, &value, indent, &mut lines);
        let lines = lines.join(line_end);
        return if text.is_empty() || text.ends_with('\n') {
            Ok([text, &lines, line_end].concat())
        } else if ends_with_a_text_block(text, container) {
            // The line end that we need would become a part of that text.
            Err("its last line has no line end".into())
        } else {
            Ok([text, line_end, &lines].concat())
        };
    };
    // Inside of a section: directly below its name, so that no comment of another entry is torn
    // off from it.
    let parent = root
        .map(|root| root.get(parents))
        .transpose()?
        .flatten()
        .and_then(|parent| match &parent.what {
            What::Map(pairs) => pairs.get(parent.position(*last)?),
            _ => None,
        })
        .ok_or("the place for the new entry is not a section")?;
    let indent = match container.parts().first() {
        Some(part) => indent_at(text, part.start).to_owned(),
        None => {
            let from = line_start(text, parent.name_at.start);
            let lead = text.get(from..parent.name_at.start).unwrap_or_default();
            " ".repeat(lead.chars().count() + 2)
        }
    };
    block(name, &value, &indent, &mut lines);
    let at = line_stop(text, parent.name_at.end);
    splice(text, at..at, &[line_end, &lines.join(line_end)].concat())
}

/// Puts another value in the place of an existing one.
pub(crate) fn replace(text: &str, root: &Node, path: &[Step], value: &Value) -> Edit<String> {
    let old = root.get(path)?.ok_or("the entry is missing")?;
    let (last, parents) = path.split_last().ok_or("the entry is missing")?;
    let container = root.get(parents)?.ok_or("the entry is missing")?;
    if let (What::Map(pairs), Some(index)) = (&container.what, container.position(*last))
        && let Some(pair) = pairs.get(index)
    {
        let rest = text.get(pair.name_at.end..).unwrap_or_default();
        let colon = rest.len() - rest.trim_start_matches(' ').len();
        if !rest.get(colon..).is_some_and(|rest| rest.starts_with(':')) {
            return Err("the entry has a form that Mytopus does not understand".into());
        }
        let from = pair.name_at.end + colon + 1;
        let new = format!(" {}", flow(value));
        return splice(text, from..old.at.end.max(from), &new);
    }
    splice(text, old.at.clone(), &flow(value))
}

/// Takes the entry at `path` out.
pub(crate) fn cut(text: &str, root: &Node, path: &[Step]) -> Edit<String> {
    let missing = || "the entry is missing".to_owned();
    let (last, parents) = path.split_last().ok_or_else(missing)?;
    let container = root.get(parents)?.ok_or_else(missing)?;
    let index = container.position(*last).ok_or_else(missing)?;
    let parts = container.parts();
    let entry = parts.get(index).ok_or_else(missing)?.clone();

    if in_brackets(text, container) {
        let before = index.checked_sub(1).and_then(|i| parts.get(i));
        let from = before.map_or(entry.start, |part| part.end);
        // An item that was added behind another one goes together with the comma between them.
        if matches!(last, Step::Item(_)) && text.get(from..entry.start) == Some(", ") {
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
        return match comma(&text, from..entry.start) {
            Some(comma) => splice(&text, comma..comma + 1, ""),
            None => Ok(text),
        };
    }

    // Whole lines. In front of the entry there may only be spaces, and the dash of a list.
    let lead = text
        .get(line_start(text, entry.start)..entry.start)
        .unwrap_or_default();
    let alone = match last {
        Step::Key(_) => lead.trim_matches(' ').is_empty(),
        Step::Item(_) => lead.trim_matches(' ') == "-",
    };
    if !alone {
        return Err("the entry shares its line with something else".into());
    }
    take_lines(text, entry)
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

/// Whether the last value is a text over several lines, which starts with `|` or `>`.
fn ends_with_a_text_block(text: &str, node: &Node) -> bool {
    let last = match &node.what {
        What::Map(pairs) => pairs.last().map(|pair| &pair.value),
        What::List(items) => items.last(),
        What::Text(_) => {
            let words = text.get(node.at.clone()).unwrap_or_default();
            return words
                .split_whitespace()
                .find(|word| !word.starts_with(['&', '!']))
                .is_some_and(|word| word.starts_with(['|', '>']));
        }
        What::Plain(_) => None,
    };
    last.is_some_and(|last| ends_with_a_text_block(text, last))
}

fn in_brackets(text: &str, node: &Node) -> bool {
    matches!(node.what, What::Map(_) | What::List(_))
        && text
            .get(node.at.start..)
            .is_some_and(|rest| rest.starts_with(['[', '{']))
}

/// Writes `name: value` or `- value` as lines.
fn block(name: Option<&str>, value: &Value, indent: &str, lines: &mut Vec<String>) {
    let lead = match name {
        Some(name) => format!("{indent}{}:", key(name)),
        None => format!("{indent}-"),
    };
    let deeper = format!("{indent}  ");
    match value {
        Value::Object(entries) if !entries.is_empty() => {
            let first = lines.len();
            if name.is_some() {
                lines.push(lead.clone());
            }
            for (name, value) in entries {
                block(Some(name), value, &deeper, lines);
            }
            // The first entry of a section in a list stands on the line with the dash.
            if name.is_none()
                && let Some(line) = lines.get_mut(first)
            {
                *line = format!("{lead} {}", line.trim_start_matches(' '));
            }
        }
        Value::Array(items) if items.iter().any(Value::is_object) => {
            lines.push(lead);
            for item in items {
                block(None, item, &deeper, lines);
            }
        }
        simple => lines.push(format!("{lead} {}", flow(simple))),
    }
}

/// A name, in quotes unless it is a simple word. `on` and `no` are not: they mean yes and no.
fn key(name: &str) -> String {
    const SPECIAL: [&str; 9] = ["y", "n", "yes", "no", "on", "off", "true", "false", "null"];
    let simple = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        && !SPECIAL.contains(&name.to_ascii_lowercase().as_str());
    if simple { name.to_owned() } else { quote(name) }
}

/// A value on one line.
fn flow(value: &Value) -> String {
    match value {
        Value::String(text) => quote(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(flow).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(entries) => {
            let entries: Vec<String> = entries
                .iter()
                .map(|(name, value)| format!("{}: {}", quote(name), flow(value)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
        simple => simple.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    const PATH: [Step; 2] = [Step::Key("mcp_servers"), Step::Key("mytopus")];

    fn known(root: Option<&Node>, path: &[Step]) -> usize {
        (0..=path.len())
            .rev()
            .find(|n| {
                root.is_some_and(|root| root.get(&path[..*n]).is_ok_and(|node| node.is_some()))
            })
            .unwrap_or(0)
    }

    fn put(text: &str, path: &[Step], value: &Value) -> Edit<String> {
        let root = read(text)?;
        add(text, root.as_ref(), path, known(root.as_ref(), path), value)
    }

    fn ours() -> Value {
        json!({"command": "/opt/a b/mytopus", "args": ["mcp", "--agent", "hermes"]})
    }

    #[track_caller]
    fn check(text: &str, wanted: &str) {
        let new = put(text, &PATH, &ours()).unwrap();
        assert_eq!(new, wanted);
        let old = read(text).unwrap();
        let root = read(&new).unwrap().unwrap();
        assert_eq!(root.get(&PATH).unwrap().unwrap().value(), ours());
        let had_section = known(old.as_ref(), &PATH) == 1;
        let path = if had_section { &PATH[..] } else { &PATH[..1] };
        if let Some(old) = &old {
            assert!(root.clone().without(path).same(old));
        }
        assert_eq!(cut(&new, &root, path).unwrap(), text);
    }

    #[test]
    fn adds_to_a_section() {
        check(
            "model: x # mine\nmcp_servers: # tools\n  # for work\n  github:\n    command: npx\n\nother: [1, 2]\n",
            "model: x # mine\nmcp_servers: # tools\n  mytopus:\n    command: \"/opt/a b/mytopus\"\n    args: [\"mcp\", \"--agent\", \"hermes\"]\n  # for work\n  github:\n    command: npx\n\nother: [1, 2]\n",
        );
    }

    #[test]
    fn keeps_wide_indentation_and_windows_line_ends() {
        check(
            "mcp_servers:\r\n    github:\r\n        url: https://a.example/é\r\n",
            "mcp_servers:\r\n    mytopus:\r\n      command: \"/opt/a b/mytopus\"\r\n      args: [\"mcp\", \"--agent\", \"hermes\"]\r\n    github:\r\n        url: https://a.example/é\r\n",
        );
    }

    #[test]
    fn adds_the_section_if_it_is_missing() {
        let lines = "mcp_servers:\n  mytopus:\n    command: \"/opt/a b/mytopus\"\n    args: [\"mcp\", \"--agent\", \"hermes\"]";
        check("", &format!("{lines}\n"));
        check(
            "# only a comment\n",
            &format!("# only a comment\n{lines}\n"),
        );
        check("a: 1", &format!("a: 1\n{lines}"));
        check(
            "---\na: |\n  text\n\n",
            &format!("---\na: |\n  text\n\n{lines}\n"),
        );
    }

    #[test]
    fn fills_an_empty_section() {
        let lines = "\n  mytopus:\n    command: \"/opt/a b/mytopus\"\n    args: [\"mcp\", \"--agent\", \"hermes\"]";
        check("mcp_servers:", &format!("mcp_servers:{lines}"));
        check(
            "mcp_servers:   # none\nb: 1\n",
            &format!("mcp_servers:   # none{lines}\nb: 1\n"),
        );
        let entry = "\"mytopus\": {\"command\": \"/opt/a b/mytopus\", \"args\": [\"mcp\", \"--agent\", \"hermes\"]}";
        check(
            "mcp_servers: {}\nb: 1\n",
            &format!("mcp_servers: {{{entry}}}\nb: 1\n"),
        );
        check(
            "mcp_servers: { a: {url: x}, } # c\n",
            &format!("mcp_servers: {{{entry},  a: {{url: x}}, }} # c\n"),
        );
    }

    #[test]
    fn adds_to_a_list_of_patches() {
        let path = [Step::Item(1)];
        let value = json!({"insert": [{"id": "mytopus", "config": {"args": []}}]});
        let text = "- insert:\n    - id: x\n      js: !!js process.env.A\n";
        let new = put(text, &path, &value).unwrap();
        assert_eq!(
            new,
            format!("{text}- insert:\n    - id: \"mytopus\"\n      config:\n        args: []\n")
        );
        let root = read(&new).unwrap().unwrap();
        assert_eq!(root.get(&path).unwrap().unwrap().value(), value);
        assert_eq!(cut(&new, &root, &path).unwrap(), text);

        let new = put("[]\n", &[Step::Item(0)], &value).unwrap();
        assert_eq!(
            new,
            "[{\"insert\": [{\"id\": \"mytopus\", \"config\": {\"args\": []}}]}]\n"
        );
        let root = read(&new).unwrap().unwrap();
        assert_eq!(cut(&new, &root, &[Step::Item(0)]).unwrap(), "[]\n");
    }

    #[test]
    fn changes_values_in_any_style() {
        let text = "mcp_servers:\n  mytopus:\n    command: old   # c\n    args:\n    - mcp\n    - --agent\n    enabled: no\n";
        let command = [PATH[0], PATH[1], Step::Key("command")];
        let args = [PATH[0], PATH[1], Step::Key("args")];
        let root = read(text).unwrap().unwrap();
        let new = replace(text, &root, &command, &json!("new")).unwrap();
        assert_eq!(new, text.replace("old", "\"new\""));
        let new = replace(text, &root, &args, &json!(["a"])).unwrap();
        assert_eq!(
            new,
            text.replace("args:\n    - mcp\n    - --agent\n", "args: [\"a\"]\n")
        );
        let new = cut(text, &root, &args).unwrap();
        assert_eq!(
            new,
            text.replace("    args:\n    - mcp\n    - --agent\n", "")
        );
    }

    #[test]
    fn what_is_not_clear_is_refused() {
        for text in [
            "a: 1\n---\nb: 2\n",
            "? {a: b}\n: c\n",
            "a: [1\n",
            "a: \"x\n",
            "a: 1\n b: 2\n",
        ] {
            assert!(read(text).is_err(), "{text}");
        }
        for text in [
            "mcp_servers: x\n",
            "a: &a\n  b: 1\nmcp_servers: *a\n",
            // Other programs take the missing line end as a part of the text.
            "a: |\n  text",
            "a:\n  - b\n  - !x >-\n    text",
        ] {
            assert!(put(text, &PATH, &ours()).is_err(), "{text}");
        }
        assert!(read(&"[".repeat(10_000)).is_err());
        assert!(read(&"- ".repeat(10_000)).is_err());
        assert!(read(&" ".repeat(LARGEST + 1)).is_err());
    }

    #[test]
    fn marks_count() {
        let a = read("a: !!js x\nb: &q 1\nc: *q\n").unwrap().unwrap();
        for other in ["a: x\nb: &q 1\nc: *q\n", "a: !!js x\nb: 1\nc: 1\n"] {
            assert!(!a.same(&read(other).unwrap().unwrap()));
        }
    }

    #[test]
    fn names_that_mean_something_else_get_quotes() {
        for name in ["on", "No", "1e3", "~", "a b", "", "-x", "null"] {
            assert!(key(name).starts_with('"'), "{name}");
        }
        assert_eq!(key("mcp_servers"), "mcp_servers");
    }

    /// Settings files as people and programs write them.
    fn yaml_text() -> impl Strategy<Value = String> {
        let entry = prop_oneof![
            Just("K: word   # note".to_owned()),
            Just("K: \"é: # 😀\"".to_owned()),
            Just("K: 'it''s'  ".to_owned()),
            Just("K:".to_owned()),
            Just("K: ~".to_owned()),
            Just("K: [a, {b: c}, ]".to_owned()),
            Just("K: { a: 1,\n   b: [ ] }".to_owned()),
            Just("K: |\n    text\n      more\n\n    end".to_owned()),
            Just("K: >-\n    fold\n    ed".to_owned()),
            Just("K:\n- x\n-   y".to_owned()),
            Just("K:\n    a: 1\n    # inside\n    b:\n      c: 2".to_owned()),
            Just("K: !!js process.env.X".to_owned()),
            Just("K: two\n  lines".to_owned()),
            Just("\"K\": 1".to_owned()),
            Just("# comment".to_owned()),
            Just("  # indented comment".to_owned()),
            Just(String::new()),
        ];
        let section = prop_oneof![
            Just(String::new()),
            Just("mcp_servers:".to_owned()),
            Just("mcp_servers: {}".to_owned()),
            Just("mcp_servers: # c".to_owned()),
            Just("mcp_servers:\n  a:\n    url: x".to_owned()),
            Just(
                "mcp_servers:\n\n    # d\n    a: {url: x}\n    b:\n      args:\n      - y"
                    .to_owned()
            ),
            Just("mcp_servers: {a: {url: x}}".to_owned()),
        ];
        (
            prop::collection::vec(entry.clone(), 0..4),
            section,
            prop::collection::vec(entry, 0..4),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(before, section, after, windows, end)| {
                let mut lines: Vec<String> = before;
                lines.push(section);
                lines.extend(after);
                let lines: Vec<String> = lines
                    .iter()
                    .enumerate()
                    .map(|(i, line)| line.replacen('K', &format!("key{i}"), 1))
                    .collect();
                let mut text = lines.join("\n");
                if end {
                    text.push('\n');
                }
                if windows {
                    text = text.replace('\n', "\r\n");
                }
                text
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]

        #[test]
        fn adding_and_removing_leaves_no_trace(text in yaml_text(), command in "[ -~é\u{7f}\u{85}\u{2028}]{0,12}") {
            let old = read(&text).unwrap();
            let value = json!({"command": command, "args": ["mcp"], "enabled": true});
            let new = match put(&text, &PATH, &value) {
                Ok(new) => new,
                Err(why) => {
                    prop_assert_eq!(why, "its last line has no line end");
                    prop_assert!(!text.ends_with('\n'));
                    return Ok(());
                }
            };
            let root = read(&new).unwrap().unwrap();
            prop_assert_eq!(root.get(&PATH).unwrap().unwrap().value(), value);
            let depth = known(old.as_ref(), &PATH) + 1;
            let path = &PATH[..depth.min(2)];
            let rest = root.clone().without(path);
            let same = old.as_ref().map_or(rest.is_empty(), |old| rest.same(old));
            prop_assert!(same, "{} -> {}", text, new);
            prop_assert_eq!(cut(&new, &root, path).unwrap(), text);
        }

        #[test]
        fn any_text_is_read_or_refused(text in "[\\[\\]{}\"'=,.#&*!|>%@`?: a1é\n\r\t\u{0}-]{0,40}") {
            if let Ok(root) = read(&text) {
                let _ = add(&text, root.as_ref(), &PATH, 0, &json!({"a": 1}));
            }
        }

        #[test]
        fn yaml_words_in_any_order_do_no_harm(
            words in prop::collection::vec(prop_oneof![
                Just("- "), Just("? "), Just(": "), Just("a"), Just("\n"), Just("\n  "), Just("|"),
                Just(">+2"), Just("---"), Just("..."), Just("&a "), Just("*a "), Just("!!x "), Just("{"),
                Just("}"), Just("["), Just("]"), Just(", "), Just("\"b\""), Just("'c'"), Just("# d"),
                Just("%YAML 1.2\n"), Just("%TAG ! x\n"), Just("<<"), Just("\\x"), Just("\t"),
            ], 0..16)
        ) {
            let text = words.concat();
            if let Ok(root) = read(&text) {
                let _ = put(&text, &PATH, &json!({"a": 1}));
                if let Some(root) = root {
                    let _ = cut(&text, &root, &PATH[..1]);
                }
            }
        }
    }
}
