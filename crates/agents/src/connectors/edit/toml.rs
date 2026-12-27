//! TOML, for settings such as Codex's `[mcp_servers.<name>]` tables.
//!
//! `toml_edit` tells us where everything stands. The file is not printed by it, because it would
//! turn Windows line ends into others.

use std::ops::Range;

use serde_json::Value;
use toml_edit::{Document, Item, Table};

use super::tree::Pair;
use super::{
    Edit, Node, Step, What, append_block, cut_in_brackets, line_end, line_start, line_stop, quote,
    splice, take_block, take_lines,
};

/// A table with a line of its own, such as `[mcp_servers.search]`.
const TABLE: &str = "table";
/// A table that is written as `a.b = 1` inside of another one.
const DOTTED: &str = "dotted";
/// A list of tables with lines of their own, such as `[[hooks]]`.
const TABLES: &str = "tables";

/// Reads a text. An empty text is an empty table.
pub(crate) fn read(text: &str) -> Edit<Option<Node>> {
    let document = Document::parse(text).map_err(|error| {
        let at = error.span().map_or(0, |span| span.start);
        let line = text.get(..at).unwrap_or(text).matches('\n').count() + 1;
        format!("line {line} can't be read")
    })?;
    Ok(Some(table(text, document.as_table())))
}

fn table(text: &str, table: &Table) -> Node {
    let pairs = table
        .iter()
        .map(|(name, item)| Pair {
            name: name.to_owned(),
            name_at: place(table.key(name).and_then(toml_edit::Key::span)),
            value: node(text, item),
        })
        .collect();
    let mut node = Node::new(place(table.span()), What::Map(pairs));
    node.implied = table.is_implicit();
    node.marks = if table.is_dotted() { DOTTED } else { TABLE }.to_owned();
    node
}

fn node(text: &str, item: &Item) -> Node {
    match item {
        Item::Table(inner) => table(text, inner),
        Item::ArrayOfTables(tables) => {
            let items = tables.iter().map(|inner| table(text, inner)).collect();
            let mut node = Node::new(place(tables.span()), What::List(items));
            node.marks = TABLES.to_owned();
            node
        }
        Item::Value(inner) => value(text, inner),
        Item::None => Node::new(0..0, What::Plain(String::new())),
    }
}

fn value(text: &str, item: &toml_edit::Value) -> Node {
    let at = place(item.span());
    let what = match item {
        toml_edit::Value::String(word) => What::Text(word.value().clone()),
        toml_edit::Value::Array(items) => {
            What::List(items.iter().map(|item| value(text, item)).collect())
        }
        toml_edit::Value::InlineTable(pairs) => What::Map(
            pairs
                .iter()
                .map(|(name, item)| Pair {
                    name: name.to_owned(),
                    name_at: place(pairs.key(name).and_then(toml_edit::Key::span)),
                    value: value(text, item),
                })
                .collect(),
        ),
        _ => What::Plain(text.get(at.clone()).unwrap_or_default().to_owned()),
    };
    Node::new(at, what)
}

fn place(span: Option<Range<usize>>) -> Range<usize> {
    span.unwrap_or_default()
}

/// Adds the table `[section.name]` at the end of the file, one more line to such a table, or one
/// more item to a list in brackets.
pub(crate) fn add(
    text: &str,
    root: &Node,
    path: &[Step],
    known: usize,
    value: &Value,
) -> Edit<String> {
    let line_end = line_end(text);
    if let [list @ .., Step::Item(_)] = path {
        return match root.get(list)? {
            Some(old) => add_item(text, old, value),
            None => add(text, root, list, known, &Value::Array(vec![value.clone()])),
        };
    }
    match (path, value) {
        ([Step::Key(section), Step::Key(name)], Value::Object(entries)) => {
            if root
                .get(&path[..1])?
                .is_some_and(|section| section.marks != TABLE)
            {
                return Err(format!("\"{section}\" is written in a short form"));
            }
            let mut lines = vec![format!("[{}.{}]", key(section), key(name))];
            for (name, value) in entries {
                lines.push(format!("{} = {}", key(name), inline(value)?));
            }
            Ok(append_block(text, &lines.join(line_end), line_end))
        }
        ([parents @ .., Step::Key(name)], _) if known == parents.len() => {
            let table = root.get(parents)?.ok_or("the table is missing")?;
            if table.marks != TABLE || table.implied {
                return Err("the table is written in a short form".into());
            }
            let at = line_stop(text, own_end(table));
            let line = format!("{line_end}{} = {}", key(name), inline(value)?);
            splice(text, at..at, &line)
        }
        ([Step::Key(table), Step::Key(name)], _) if known == 0 => {
            let line = format!("{} = {}", key(name), inline(value)?);
            let block = [format!("[{}]", key(table)), line].join(line_end);
            Ok(append_block(text, &block, line_end))
        }
        _ => Err("the new entry has no place".into()),
    }
}

/// Adds an item behind the last one, on the same line, so that every comment stays where it is.
fn add_item(text: &str, list: &Node, value: &Value) -> Edit<String> {
    if !is_in_brackets(list) {
        return Err("a list in brackets was expected, but something else is there".into());
    }
    let item = inline(value)?;
    match list.parts().last() {
        Some(last) => splice(text, last.end..last.end, &format!(", {item}")),
        None => {
            let at = list.at.start + 1;
            splice(text, at..at, &item)
        }
    }
}

/// Whether this is a list such as `["a", "b"]`, and not one of tables.
fn is_in_brackets(node: &Node) -> bool {
    matches!(node.what, What::List(_)) && node.marks.is_empty()
}

/// Puts another value in the place of an existing one.
pub(crate) fn replace(text: &str, root: &Node, path: &[Step], value: &Value) -> Edit<String> {
    let old = root.get(path)?.ok_or("the entry is missing")?;
    if old.marks.is_empty() {
        return splice(text, old.at.clone(), &inline(value)?);
    }
    let without = cut(text, root, path)?;
    let root = read(&without)?.ok_or("the entry is missing")?;
    let mut known = path.len().saturating_sub(1);
    while known > 0 && root.get(path.get(..known).unwrap_or(path))?.is_none() {
        known -= 1;
    }
    add(&without, &root, path, known, value)
}

/// Takes the entry at `path` out: a table with everything below it, or the lines of one value.
pub(crate) fn cut(text: &str, root: &Node, path: &[Step]) -> Edit<String> {
    let missing = || "the entry is missing".to_owned();
    let (last, parents) = path.split_last().ok_or_else(missing)?;
    let container = root.get(parents)?.ok_or_else(missing)?;
    let entry = container.get(&[*last])?.ok_or_else(missing)?;
    if entry.marks.is_empty() {
        let index = container.position(*last).ok_or_else(missing)?;
        if is_in_brackets(container) {
            return cut_in_brackets(text, container, index);
        }
        let place = container.parts().get(index).ok_or_else(missing)?.clone();
        let lead = text.get(line_start(text, place.start)..place.start);
        if container.marks != TABLE || !lead.is_some_and(|lead| lead.trim().is_empty()) {
            return Err("the entry is written in a short form".into());
        }
        return take_lines(text, place);
    }
    let mut blocks = Vec::new();
    tables(entry, &mut blocks);
    blocks.sort_by_key(|block| std::cmp::Reverse(block.start));
    let mut text = text.to_owned();
    for block in blocks {
        let place = line_start(&text, block.start)..line_stop(&text, block.end);
        let first = text.get(line_stop(&text, block.start)..);
        let windows = first.is_some_and(|rest| rest.starts_with("\r\n"));
        text = take_block(&text, place, if windows { "\r\n" } else { "\n" })?;
    }
    Ok(text)
}

/// All tables with a line of their own in and below `node`, from that line to their last value.
fn tables(node: &Node, out: &mut Vec<Range<usize>>) {
    if node.marks == TABLE && !node.implied {
        out.push(node.at.start..own_end(node));
    }
    match &node.what {
        What::Map(pairs) => pairs.iter().for_each(|pair| tables(&pair.value, out)),
        What::List(items) => items.iter().for_each(|item| tables(item, out)),
        _ => {}
    }
}

/// Where the lines of a table stop, without the tables below it.
fn own_end(table: &Node) -> usize {
    let What::Map(pairs) = &table.what else {
        return table.at.end;
    };
    pairs
        .iter()
        .filter_map(|pair| match pair.value.marks.as_str() {
            "" => Some(pair.value.at.end),
            DOTTED => Some(own_end(&pair.value)),
            _ => None,
        })
        .fold(table.at.end, usize::max)
}

fn key(name: &str) -> String {
    let simple = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if !name.is_empty() && name.chars().all(simple) {
        name.to_owned()
    } else {
        quote(name)
    }
}

/// A value on one line.
fn inline(value: &Value) -> Edit<String> {
    Ok(match value {
        Value::Null => return Err("an empty value can't be written".into()),
        Value::String(text) => quote(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(inline).collect::<Edit<_>>()?;
            format!("[{}]", items.join(", "))
        }
        Value::Object(entries) if entries.is_empty() => "{}".into(),
        Value::Object(entries) => {
            let entries: Vec<String> = entries
                .iter()
                .map(|(name, value)| Ok(format!("{} = {}", key(name), inline(value)?)))
                .collect::<Edit<_>>()?;
            format!("{{ {} }}", entries.join(", "))
        }
        simple => simple.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    const PATH: [Step; 2] = [Step::Key("mcp_servers"), Step::Key("mytopus")];

    fn tree(text: &str) -> Node {
        read(text).unwrap().unwrap()
    }

    fn put(text: &str, value: &Value) -> String {
        add(text, &tree(text), &PATH, 0, value).unwrap()
    }

    #[test]
    fn adds_a_table_at_the_end() {
        let text =
            "model = \"x\" # mine\r\n\r\n[mcp_servers.search]\r\nurl = 'https://a.example'\r\n";
        let new = put(
            text,
            &json!({"command": "C:\\a b\\m.exe", "args": ["mcp"], "env": {"A": "1"}}),
        );
        assert_eq!(
            new,
            format!(
                "{text}\r\n[mcp_servers.mytopus]\r\ncommand = \"C:\\\\a b\\\\m.exe\"\r\nargs = [\"mcp\"]\r\nenv = {{ A = \"1\" }}\r\n"
            )
        );
        assert_eq!(cut(&new, &tree(&new), &PATH).unwrap(), text);
    }

    #[test]
    fn removes_what_the_agent_added_below_our_table() {
        let text = "a = 1\n\n[mcp_servers.mytopus]\ncommand = \"x\" # ours\nargs = [\n  \"y\",\n]\n# mine\n\n[b]\nc = 2\n\n[mcp_servers.mytopus.tools.find]\nmode = \"ok\"\n\n[d]\n";
        assert_eq!(
            cut(text, &tree(text), &PATH).unwrap(),
            "a = 1\n# mine\n\n[b]\nc = 2\n\n[d]\n"
        );
    }

    #[test]
    fn changes_single_values() {
        let text = "[mcp_servers.mytopus]\ncommand = 'old' # c\nenabled = false\n\n[mcp_servers.mytopus.env]\nA = \"1\"\n\n[z]\n";
        let command = [PATH[0], PATH[1], Step::Key("command")];
        let new = replace(text, &tree(text), &command, &json!("new")).unwrap();
        assert_eq!(new, text.replace("'old'", "\"new\""));
        let args = [PATH[0], PATH[1], Step::Key("args")];
        let new = add(text, &tree(text), &args, 2, &json!(["a"])).unwrap();
        assert_eq!(
            new,
            text.replace("enabled = false\n", "enabled = false\nargs = [\"a\"]\n")
        );
        assert_eq!(cut(&new, &tree(&new), &args).unwrap(), text);
        let env = [PATH[0], PATH[1], Step::Key("env")];
        let new = replace(text, &tree(text), &env, &json!({"B": "2"})).unwrap();
        assert_eq!(
            new,
            "[mcp_servers.mytopus]\ncommand = 'old' # c\nenabled = false\nenv = { B = \"2\" }\n\n[z]\n"
        );
    }

    #[test]
    fn short_forms_are_refused() {
        for text in [
            "mcp_servers = { a = { command = \"x\" } }\n",
            "mcp_servers.a.command = \"x\"\n",
        ] {
            assert!(
                add(text, &tree(text), &PATH, 1, &json!({"command": "y"})).is_err(),
                "{text}"
            );
        }
        let text = "[mcp_servers]\nmytopus = { command = \"x\" }\n";
        assert!(cut(text, &tree(text), &[PATH[0], PATH[1], Step::Key("command")]).is_err());
        assert_eq!(
            cut(text, &tree(text), &PATH).unwrap(),
            "[mcp_servers]\n".to_owned()
        );
    }

    #[test]
    fn items_of_a_list() {
        let place = [Step::Key("permission"), Step::Key("allow")];
        for (text, new) in [
            ("a = 1\n", "a = 1\n\n[permission]\nallow = [\"x\"]\n"),
            ("a = 1", "a = 1\n\n[permission]\nallow = [\"x\"]"),
            (
                "[permission]\r\ndeny = ['y']\r\n\r\n[z]\r\n",
                "[permission]\r\ndeny = ['y']\r\nallow = [\"x\"]\r\n\r\n[z]\r\n",
            ),
            (
                "[permission]\nallow = [ ] # none\n",
                "[permission]\nallow = [\"x\" ] # none\n",
            ),
            (
                "[permission]\nallow = [ # a, b\n]\n",
                "[permission]\nallow = [\"x\" # a, b\n]\n",
            ),
            (
                "[permission]\nallow = [\n  'a', # one, two\n  'b', # ]\n]\n",
                "[permission]\nallow = [\n  'a', # one, two\n  'b', \"x\", # ]\n]\n",
            ),
            (
                "permission.allow = ['a']\n",
                "permission.allow = ['a', \"x\"]\n",
            ),
            (
                "permission = {allow = ['a']}",
                "permission = {allow = ['a', \"x\"]}",
            ),
        ] {
            let old = tree(text);
            let length = old
                .get(&place)
                .unwrap()
                .map_or(0, |list| list.parts().len());
            let known = usize::from(old.get(&place[..1]).unwrap().is_some());
            let item = [place[0], place[1], Step::Item(length)];
            let added = add(text, &old, &item, known, &json!("x")).unwrap();
            assert_eq!(added, new);
            // What we made besides the item goes away with it.
            let ours = match (known, text.contains("allow")) {
                (0, _) => &item[..1],
                (_, false) => &item[..2],
                _ => &item[..],
            };
            assert_eq!(cut(&added, &tree(&added), ours).unwrap(), text);
        }
        for text in [
            "permission = {}\n",
            "permission.deny = []\n",
            "[[permission.allow]]\na = 1\n",
            "[permission.other]\na = 1\n",
        ] {
            let old = tree(text);
            let item = [place[0], place[1], Step::Item(0)];
            assert!(add(text, &old, &item, 1, &json!("x")).is_err(), "{text}");
        }
        // The person has put something around ours.
        for (text, index, rest) in [
            ("allow = [\"x\", 'a']\n", 0, "allow = ['a']\n"),
            ("allow = ['a', \"x\", 'b']\n", 1, "allow = ['a', 'b']\n"),
            (
                "allow = [\n  'a',\n  \"x\",\n]\n",
                1,
                "allow = [\n  'a',\n  \n]\n",
            ),
            ("allow = [\"x\",]\n", 0, "allow = []\n"),
        ] {
            let item = [Step::Key("allow"), Step::Item(index)];
            assert_eq!(cut(text, &tree(text), &item).unwrap(), rest);
        }
    }

    #[test]
    fn errors_only_name_the_line() {
        assert_eq!(
            read("a = 1\nkey = content\n").unwrap_err(),
            "line 2 can't be read"
        );
        assert!(read(&format!("a = {}", "[".repeat(100_000))).is_err());
    }

    fn toml_text() -> impl Strategy<Value = String> {
        let line = prop_oneof![
            Just("# note".to_owned()),
            Just(String::new()),
            "[a-z]{1,3}".prop_map(|k| format!("{k} = 'é \\ x'  # c")),
            "[a-z]{1,3}".prop_map(|k| format!("  \"{k} ü\" = [ 1,\n   2, ]")),
            "[a-z]{1,3}".prop_map(|k| format!("{k} = {{ b = \"\"\"\nx\n\"\"\" }}")),
            "[a-z]{1,3}".prop_map(|k| format!("[{k}]")),
            "[a-z]{1,3}".prop_map(|k| format!("[mcp_servers.{k}] # 😀")),
            "[a-z]{1,3}".prop_map(|k| format!("[[list_{k}]]")),
        ];
        (
            prop::collection::vec(line, 0..12),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(lines, windows, end)| {
                let mut text = lines.join("\n");
                if end {
                    text.push('\n');
                }
                if windows {
                    text = text.replace('\n', "\r\n");
                }
                text
            })
            .prop_filter("valid", |text| read(text).is_ok())
    }

    proptest! {
        #![proptest_config(ProptestConfig { max_global_rejects: 100_000, ..ProptestConfig::with_cases(1000) })]

        #[test]
        fn adding_and_removing_leaves_no_trace(text in toml_text(), command in "[ -~é\u{7f}\u{85}]{0,12}") {
            let old = tree(&text);
            let value = json!({"command": command, "args": ["mcp", "--agent", "codex"]});
            let one = put(&text, &value);
            prop_assert!(one.starts_with(&text));
            let other = [PATH[0], Step::Key("zz-2")];
            let two = add(&one, &tree(&one), &other, 1, &json!({"url": "https://a.example"})).unwrap();
            let read = tree(&two);
            prop_assert_eq!(read.get(&PATH).unwrap().unwrap().value(), value);
            prop_assert!(read.clone().without(&PATH).without(&other).same(&old));
            // In both orders.
            let rest = cut(&two, &read, &other).unwrap();
            prop_assert_eq!(&rest, &one);
            prop_assert_eq!(&cut(&rest, &tree(&rest), &PATH).unwrap(), &text);
            let rest = cut(&two, &read, &PATH).unwrap();
            prop_assert_eq!(&cut(&rest, &tree(&rest), &other).unwrap(), &text);
        }

        /// The same for a list in a table that was not there before, together with a tool.
        #[test]
        fn a_new_list_leaves_no_trace(text in toml_text(), tool_first in any::<bool>()) {
            let item = [Step::Key("zz-2"), Step::Key("allow"), Step::Item(0)];
            let one = put(&text, &json!({"command": "x"}));
            let two = add(&one, &tree(&one), &item, 0, &json!("y(*)")).unwrap();
            let read = tree(&two);
            prop_assert_eq!(read.get(&item[..2]).unwrap().unwrap().value(), json!(["y(*)"]));
            let mut order = [&PATH[..], &item[..1]];
            if !tool_first {
                order.reverse();
            }
            let rest = cut(&two, &read, order[0]).unwrap();
            prop_assert_eq!(&cut(&rest, &tree(&rest), order[1]).unwrap(), &text);
        }

        #[test]
        fn any_text_is_read_or_refused(text in "[\\[\\]{}\"'=,.# a1é\n\r\u{0}]{0,40}") {
            if let Ok(Some(root)) = read(&text) {
                let _ = add(&text, &root, &PATH, 0, &json!({"a": 1}));
            }
        }
    }
}
