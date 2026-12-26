//! A settings file while it is being edited. Every step is checked by reading the result again.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{Edit, Node, Step, What, decode, encode, json, line_end, toml, yaml};

/// How a settings file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// Plain JSON, for programs that accept nothing else.
    Json,
    /// JSON that may have comments and a comma after the last entry.
    Jsonc,
    Toml,
    Yaml,
}

impl Format {
    /// Reads a text. `None` means that there is nothing in it yet.
    pub fn read(self, text: &str) -> Edit<Option<Node>> {
        match self {
            Format::Json => json::read(text, false),
            Format::Jsonc => json::read(text, true),
            Format::Toml => toml::read(text),
            Format::Yaml => yaml::read(text),
        }
    }

    fn add(
        self,
        text: &str,
        root: Option<&Node>,
        path: &[Step],
        known: usize,
        value: &Value,
    ) -> Edit<String> {
        match (self, root) {
            (Format::Json | Format::Jsonc, _) => json::add(text, root, path, known, value),
            (Format::Yaml, _) => yaml::add(text, root, path, known, value),
            (Format::Toml, Some(root)) => toml::add(text, root, path, known, value),
            (Format::Toml, None) => Err("it can't be read".into()),
        }
    }

    fn replace(self, text: &str, root: &Node, path: &[Step], value: &Value) -> Edit<String> {
        match self {
            Format::Json | Format::Jsonc => json::replace(text, root, path, value),
            Format::Toml => toml::replace(text, root, path, value),
            Format::Yaml => yaml::replace(text, root, path, value),
        }
    }

    fn cut(self, text: &str, root: &Node, path: &[Step]) -> Edit<String> {
        match self {
            Format::Json | Format::Jsonc => json::cut(text, root, path),
            Format::Toml => toml::cut(text, root, path),
            Format::Yaml => yaml::cut(text, root, path),
        }
    }
}

/// The note in [`Settings::created`] for a file that did not exist before.
pub(crate) const FILE: &str = "file";
/// The same for a file that existed, but was empty.
const CONTENT: &str = "content";

/// One settings file.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    format: Format,
    mark: bool,
    text: String,
    root: Option<Node>,
    /// What Mytopus made besides its own entries: the file, or sections such as `/mcpServers`.
    /// They go away again as soon as nothing else is in them.
    created: BTreeSet<String>,
}

impl Settings {
    /// `data` is `None` if there is no such file. `created` is what [`Settings::created`] said the
    /// last time.
    pub fn open(format: Format, data: Option<&[u8]>, created: &[String]) -> Edit<Self> {
        let (mark, text) = decode(data.unwrap_or_default())?;
        let created = match data {
            Some(_) => created.iter().cloned().collect(),
            None => BTreeSet::from([FILE.to_owned()]),
        };
        Ok(Self {
            format,
            mark,
            root: format.read(text)?,
            text: text.to_owned(),
            created,
        })
    }

    pub fn root(&self) -> Option<&Node> {
        self.root.as_ref()
    }

    pub fn get(&self, path: &[Step]) -> Edit<Option<&Node>> {
        self.root.as_ref().map_or(Ok(None), |root| root.get(path))
    }

    pub fn created(&self) -> Vec<String> {
        self.created.iter().cloned().collect()
    }

    /// Whether Mytopus made this file.
    pub fn is_our_file(&self) -> bool {
        self.created.contains(FILE)
    }

    /// Makes `value` the value at `path`. Sections that are missing are added.
    pub fn set(&mut self, path: &[Step], value: &Value) -> Edit<()> {
        let mut known = 0;
        for steps in 0..=path.len() {
            match self.get(path.get(..steps).unwrap_or(path))? {
                Some(_) => known = steps,
                None => break,
            }
        }
        let text = if known == path.len() {
            if self.get(path)?.is_some_and(|old| old.value() == *value) {
                return Ok(());
            }
            let root = self.root.as_ref().ok_or("it is empty")?;
            self.format.replace(&self.text, root, path, value)?
        } else {
            self.format
                .add(&self.text, self.root.as_ref(), path, known, value)?
        };
        let was_empty = self.root.is_none();
        let changed = path.get(..known + 1).unwrap_or(path);
        let root = self.checked(&text, changed)?;
        let arrived = root.as_ref().map_or(Ok(None), |root| root.get(path))?;
        if !arrived.is_some_and(|new| new.value() == *value) {
            return Err(unexpected());
        }
        if was_empty && !self.created.contains(FILE) {
            self.created.insert(CONTENT.to_owned());
        }
        for steps in known + 1..path.len() {
            if let Some(name) = path.get(..steps).and_then(section_name) {
                self.created.insert(name);
            }
        }
        self.text = text;
        self.root = root;
        Ok(())
    }

    /// Adds `value` as the last item of the list at `path`.
    pub fn push(&mut self, path: &[Step], value: &Value) -> Edit<()> {
        let length = match self.get(path)?.map(|node| &node.what) {
            Some(What::List(items)) => items.len(),
            _ => 0,
        };
        let mut place = path.to_vec();
        place.push(Step::Item(length));
        self.set(&place, value)
    }

    /// Takes the value at `path` out, if it is there.
    pub fn remove(&mut self, path: &[Step]) -> Edit<()> {
        let Some(root) = &self.root else {
            return Ok(());
        };
        if root.get(path)?.is_none() {
            return Ok(());
        }
        let text = self.format.cut(&self.text, root, path)?;
        let root = self.format.read(&text).map_err(|_| unexpected())?;
        // The new text counts as a whole: in a list, the next item has the same path now.
        if !is_same(&without(&self.root, path), &root) {
            return Err(unexpected());
        }
        self.root = root;
        self.text = text;
        Ok(())
    }

    /// Reads a new text and makes sure that nothing changed except what is at `path`.
    fn checked(&self, text: &str, path: &[Step]) -> Edit<Option<Node>> {
        let new = self.format.read(text).map_err(|_| unexpected())?;
        let same = is_same(&without(&self.root, path), &without(&new, path));
        if same { Ok(new) } else { Err(unexpected()) }
    }

    /// Takes the sections away that Mytopus made and that are empty now.
    pub fn tidy(&mut self) -> Edit<()> {
        let mut sections: Vec<String> = self
            .created
            .iter()
            .filter(|name| name.starts_with('/'))
            .cloned()
            .collect();
        // The inner ones first.
        sections.sort_by_key(|name| std::cmp::Reverse(name.matches('/').count()));
        for section in sections {
            let path: Vec<Step> = section.split('/').skip(1).map(Step::Key).collect();
            match self.get(&path)?.map(Node::is_empty) {
                Some(true) => self.remove(&path)?,
                Some(false) => continue,
                None => {}
            }
            self.created.remove(&section);
        }
        let ours = self.created.contains(FILE) || self.created.contains(CONTENT);
        if let Some(root) = self.root.as_ref().filter(|root| ours && root.is_empty()) {
            // Only brackets are left. What was in front of them was there before.
            let after = self.text.get(root.at.end..).unwrap_or_default();
            if after.trim().is_empty() {
                let before = self.text.get(..root.at.start).unwrap_or_default();
                self.text = before.to_owned();
                self.root = self.format.read(&self.text)?;
                self.created.remove(CONTENT);
            }
        }
        Ok(())
    }

    /// Leaves an empty list in a file that has nothing but comments left, for a program that can't
    /// read such a file. A file that was like this before stays as it was.
    pub fn keep_list(&mut self) -> Edit<()> {
        let left = !self.text.trim().is_empty() || !self.is_our_file();
        if self.root.is_some() || !left || self.created.contains(CONTENT) {
            return Ok(());
        }
        let end = line_end(&self.text);
        let gap = match self.text.is_empty() || self.text.ends_with('\n') {
            true => "",
            false => end,
        };
        self.text = [&self.text, gap, "[]", end].concat();
        self.root = self.format.read(&self.text)?;
        Ok(())
    }

    /// The new content of the file. `None` if Mytopus made the file and nothing is left in it.
    pub fn finish(&self) -> Option<Vec<u8>> {
        if self.is_our_file() && self.text.trim().is_empty() {
            return None;
        }
        Some(encode(self.mark, &self.text))
    }
}

fn without(root: &Option<Node>, path: &[Step]) -> Option<Node> {
    root.clone().map(|root| root.without(path))
}

/// Whether two files say the same. One without anything in it says as much as an empty section.
fn is_same(one: &Option<Node>, other: &Option<Node>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => one.same(other),
        (Some(rest), None) | (None, Some(rest)) => rest.is_empty(),
        (None, None) => true,
    }
}

/// `/hooks/SessionStart` for the way to a section. `None` if a list is on the way.
fn section_name(path: &[Step]) -> Option<String> {
    path.iter()
        .map(|step| match step {
            Step::Key(key) => Some(format!("/{key}")),
            Step::Item(_) => None,
        })
        .collect()
}

fn unexpected() -> String {
    "a test change did not give the expected result".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    const ENTRY: [Step; 2] = [Step::Key("mcpServers"), Step::Key("mytopus")];
    const HOOKS: [Step; 2] = [Step::Key("hooks"), Step::Key("SessionStart")];

    fn open(format: Format, text: &str, created: &[String]) -> Settings {
        Settings::open(format, Some(text.as_bytes()), created).unwrap()
    }

    #[test]
    fn a_new_file_goes_away_again() {
        for format in [Format::Json, Format::Jsonc, Format::Toml, Format::Yaml] {
            let mut settings = Settings::open(format, None, &[]).unwrap();
            settings.set(&ENTRY, &json!({"command": "x"})).unwrap();
            let data = settings.finish().unwrap();
            let mut settings = Settings::open(format, Some(&data), &settings.created()).unwrap();
            assert!(settings.is_our_file());
            settings.remove(&ENTRY).unwrap();
            settings.tidy().unwrap();
            assert_eq!(settings.finish(), None, "{format:?}");
        }
    }

    #[test]
    fn sections_with_other_entries_stay() {
        let mut settings = Settings::open(Format::Json, None, &[]).unwrap();
        settings.set(&ENTRY, &json!({"command": "x"})).unwrap();
        settings
            .set(&[ENTRY[0], Step::Key("mine")], &json!({"command": "y"}))
            .unwrap();
        settings.remove(&ENTRY).unwrap();
        settings.tidy().unwrap();
        assert_eq!(
            settings.finish().unwrap(),
            b"{\n  \"mcpServers\": {\n    \"mine\": {\n      \"command\": \"y\"\n    }\n  }\n}\n"
        );
        // Still known, for the day when it is empty.
        assert_eq!(settings.created(), ["/mcpServers", "file"]);
    }

    #[test]
    fn existing_empty_files_and_sections_come_back() {
        for (format, text) in [
            (Format::Json, ""),
            (Format::Json, "\r\n  "),
            (Format::Json, "\u{feff}{}"),
            (Format::Jsonc, "{\n}"),
            (Format::Json, "{\"mcpServers\": {}}"),
            (Format::Json, "{\n  \"mcpServers\": {\n  }\n}\n"),
            (Format::Yaml, "# mine"),
            (Format::Yaml, "mcpServers:\n"),
            (Format::Toml, "\u{feff}# mine\n"),
        ] {
            let mut settings = open(format, text, &[]);
            settings.set(&ENTRY, &json!({"command": "x"})).unwrap();
            assert_ne!(settings.finish().unwrap(), text.as_bytes());
            let created = settings.created();
            let mut settings =
                Settings::open(format, settings.finish().as_deref(), &created).unwrap();
            settings.remove(&ENTRY).unwrap();
            settings.tidy().unwrap();
            assert_eq!(settings.finish().unwrap(), text.as_bytes(), "{text:?}");
        }
    }

    #[test]
    fn setting_the_same_again_changes_nothing() {
        let text = "{\"mcpServers\": {\"mytopus\": { \"args\": [ ], \"command\":\"x\" }}}";
        let mut settings = open(Format::Json, text, &[]);
        settings
            .set(&ENTRY, &json!({"command": "x", "args": []}))
            .unwrap();
        assert_eq!(settings.finish().unwrap(), text.as_bytes());
    }

    #[test]
    fn other_content_in_the_place_is_refused() {
        for (format, text) in [
            (Format::Json, "{\"mcpServers\": []}"),
            (Format::Json, "{\"mcpServers\": null}"),
            (Format::Json, "[]"),
            (Format::Json, "{\"mcpServers\": {}, \"mcpServers\": {}}"),
            (Format::Toml, "mcpServers = 1\n"),
            (Format::Yaml, "mcpServers: 1\n"),
            (Format::Yaml, "mcpServers: {}\nmcpServers:\n  a: 1\n"),
            (Format::Yaml, "a: 1\n...\n"),
        ] {
            let mut settings = open(format, text, &[]);
            assert!(settings.set(&ENTRY, &json!({"a": 1})).is_err(), "{text}");
            assert_eq!(settings.finish().unwrap(), text.as_bytes());
        }
    }

    #[test]
    fn items_in_the_middle_of_a_list_can_go() {
        for (format, text, rest) in [
            (
                Format::Json,
                "{\"hooks\": {\"SessionStart\": [ {\"a\": 1}, {\"b\": 2}, {\"c\": 3} ]}}",
                "{\"hooks\": {\"SessionStart\": [ {\"a\": 1}, {\"c\": 3} ]}}",
            ),
            (
                Format::Toml,
                "[[hooks.SessionStart]]\na = 1\n\n[[hooks.SessionStart]]\nb = 2\n\n\
                 [[hooks.SessionStart]]\nc = 3\n",
                "[[hooks.SessionStart]]\na = 1\n\n[[hooks.SessionStart]]\nc = 3\n",
            ),
            (
                Format::Yaml,
                "hooks:\n  SessionStart:\n  - a: 1\n  - b: 2\n  - c: 3\n",
                "hooks:\n  SessionStart:\n  - a: 1\n  - c: 3\n",
            ),
        ] {
            let mut settings = open(format, text, &[]);
            settings
                .remove(&[HOOKS[0], HOOKS[1], Step::Item(1)])
                .unwrap();
            let left = String::from_utf8(settings.finish().unwrap()).unwrap();
            assert_eq!(left, rest);
        }
    }

    #[test]
    fn a_change_that_touches_something_else_is_noticed() {
        let settings = open(Format::Json, "{\"a\": 1, \"b\": {\"c\": 2}}", &[]);
        let place = [Step::Key("b"), Step::Key("d")];
        for (text, good) in [
            ("{\"a\": 1, \"b\": {\"c\": 2, \"d\": 3}}", true),
            ("{\"a\": 2, \"b\": {\"c\": 2, \"d\": 3}}", false),
            ("{\"b\": {\"c\": 2, \"d\": 3}, \"a\": 1}", false),
            ("{\"a\": 1, \"b\": {\"d\": 3}}", false),
            ("{\"a\": 1, \"b\": {\"c\": 2, \"d\": 3}", false),
            ("", false),
        ] {
            assert_eq!(settings.checked(text, &place).is_ok(), good, "{text}");
        }
    }

    proptest! {
        /// Several entries, a list and a refresh in between, in any order of removal.
        #[test]
        fn many_changes_leave_no_trace(
            start in prop_oneof![
                Just("{}"), Just("{\n}\n"), Just("{ \"a\": [1, 2] }"), Just(" "),
                Just("{\r\n  \"a\": 1,\r\n  \"hooks\": {\r\n    \"Stop\": []\r\n  }\r\n}"),
                Just("{\n\t\"mcpServers\": {\"b\": {\"url\": \"x\"}},\n\t\"hooks\": {\"SessionStart\": [{\"hooks\": []}]}\n}"),
            ],
            order in Just(vec![0, 1, 2]).prop_shuffle(),
        ) {
            let mut settings = open(Format::Json, start, &[]);
            let other = [ENTRY[0], Step::Key("search")];
            settings.set(&ENTRY, &json!({"command": "x"})).unwrap();
            settings.push(&HOOKS, &json!({"hooks": [{"command": "h"}]})).unwrap();
            settings.set(&other, &json!({"url": "u"})).unwrap();
            settings.set(&[ENTRY[0], ENTRY[1], Step::Key("args")], &json!(["a"])).unwrap();
            settings.set(&[ENTRY[0], ENTRY[1], Step::Key("command")], &json!("y")).unwrap();
            let created = settings.created();
            let mut settings = open(
                Format::Json, std::str::from_utf8(&settings.finish().unwrap()).unwrap(), &created,
            );
            for step in order {
                match step {
                    0 => settings.remove(&ENTRY).unwrap(),
                    1 => settings.remove(&other).unwrap(),
                    _ => {
                        let last = match &settings.get(&HOOKS).unwrap().unwrap().what {
                            What::List(items) => items.len() - 1,
                            _ => unreachable!(),
                        };
                        settings.remove(&[HOOKS[0], HOOKS[1], Step::Item(last)]).unwrap();
                    }
                }
            }
            settings.tidy().unwrap();
            prop_assert_eq!(settings.finish().unwrap(), start.as_bytes());
            prop_assert!(settings.created().is_empty());
        }

        /// The same for a file that is one long list, as DeepSeek Harness has it.
        #[test]
        fn items_of_a_list_leave_no_trace(
            start in prop_oneof![
                Just(""), Just("# mine\n"), Just("[]\n"), Just("# mine\r\n[ ]"), Just("[a, b]"),
                Just("[ {a: 1}, # c\r\n]\r\n"), Just("[\n  a,\n  [b]\n]\n"), Just("- a: 1\n- b"),
            ],
            order in Just(vec![1, 2, 3]).prop_shuffle(),
        ) {
            let mut settings = open(Format::Yaml, start, &[]);
            for number in 1..=3 {
                settings.push(&[], &json!({"new": number})).unwrap();
            }
            for number in order {
                let list = settings.root().unwrap().value();
                let mut items = list.as_array().unwrap().iter();
                let index = items.position(|item| item["new"] == json!(number)).unwrap();
                settings.remove(&[Step::Item(index)]).unwrap();
            }
            settings.tidy().unwrap();
            prop_assert_eq!(settings.finish().unwrap(), start.as_bytes());
        }
    }
}
