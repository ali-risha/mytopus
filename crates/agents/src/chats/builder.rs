//! Puts a chat together while its file is being read, without ever holding more than a fixed
//! amount. Of a chat that is too long, the beginning and the end are kept: how it started and
//! how it ended is what a person looks for later.

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, RandomState};

use mytopus_core::chat::{Chat, Message, Role};
use serde_json::Value;

use super::text;

/// How much of a chat is kept.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Messages in a chat, the uses of tools included.
    messages: usize,
    /// Bytes of text in a chat.
    text: usize,
    /// Characters in one message.
    message: usize,
}

const LIMITS: Limits = Limits {
    messages: 20_000,
    text: 8 * 1024 * 1024,
    message: 200_000,
};

/// Most ids that are remembered at once. More only appear in damaged or hostile files.
const MOST_IDS: usize = 500_000;

/// Name of the "tool" for remarks by Mytopus itself, so that nobody takes them for words of the
/// person or the assistant.
const OWN_NAME: &str = "mytopus";

struct Entry {
    message: Message,
    /// Hash of the id under which a tool's output will arrive.
    id: Option<u64>,
    /// Whether a tool's output was already added.
    answered: bool,
}

impl Entry {
    fn new(role: Role, text: String, at: Option<String>, tool: Option<String>) -> Self {
        Self {
            message: Message {
                role,
                text,
                at,
                tool,
            },
            id: None,
            answered: false,
        }
    }

    fn size(&self) -> usize {
        self.message.text.len()
    }
}

/// A chat in the making.
///
/// Messages are numbered from 0. The first ones are in `first`, the newest ones in `last`, and
/// `missing` counts those that were dropped in between.
pub struct Builder {
    chat: Chat,
    limits: Limits,
    first: Vec<Entry>,
    first_size: usize,
    last: VecDeque<Entry>,
    last_size: usize,
    missing: usize,
    /// The message number of each use of a tool, by the hash of its id.
    tools: HashMap<u64, usize>,
    hasher: RandomState,
    /// Times of the earliest and the latest message.
    earliest: Option<String>,
    latest: Option<String>,
}

impl Builder {
    pub fn new(agent: &str, session: &str) -> Self {
        Self::with_limits(agent, session, LIMITS)
    }

    fn with_limits(agent: &str, session: &str, limits: Limits) -> Self {
        Self {
            chat: Chat {
                agent: agent.to_string(),
                session: session.to_string(),
                title: None,
                folder: None,
                started: None,
                ended: None,
                messages: Vec::new(),
            },
            limits,
            first: Vec::new(),
            first_size: 0,
            last: VecDeque::new(),
            last_size: 0,
            missing: 0,
            tools: HashMap::new(),
            hasher: RandomState::new(),
            earliest: None,
            latest: None,
        }
    }

    /// Sets the title. An empty one changes nothing.
    pub fn title(&mut self, title: &str) {
        if let Some(title) = text::title(title) {
            self.chat.title = Some(title);
        }
    }

    /// Sets the folder the agent worked in. Only the first one counts: that is where the chat
    /// started.
    pub fn folder(&mut self, folder: &str) {
        let usable = !folder.trim().is_empty() && !folder.contains(char::is_control);
        if self.chat.folder.is_none() && usable {
            self.chat.folder = Some(folder.to_string());
        }
    }

    /// Times from outside the messages. They only count if the messages have none.
    pub fn times(&mut self, started: Option<String>, ended: Option<String>) {
        self.chat.started = started.or(self.chat.started.take());
        self.chat.ended = ended.or(self.chat.ended.take());
    }

    /// Something the person wrote. Nothing is added if there is no text in it.
    pub fn user(&mut self, text: &str, at: Option<String>) {
        self.words(Role::User, text, at);
    }

    /// Something the assistant answered. Nothing is added if there is no text in it.
    pub fn assistant(&mut self, text: &str, at: Option<String>) {
        self.words(Role::Assistant, &text::without_reasoning(text), at);
    }

    fn words(&mut self, role: Role, text: &str, at: Option<String>) {
        let text = text::clean(text);
        if !text.is_empty() {
            let text = text::shorten_middle(&text, self.limits.message);
            self.push(Entry::new(role, text, at, None));
        }
    }

    /// The assistant used a tool. Some agents write that down twice, so a use that still waits
    /// for its output is not added again. After that, the same id means another use, because
    /// not every AI model gives each use an id of its own.
    pub fn tool(&mut self, id: Option<&str>, name: &str, input: &Value, at: Option<String>) {
        let number = id.and_then(|id| self.tool_entry(id));
        if number
            .and_then(|number| self.entry(number))
            .is_some_and(|entry| !entry.answered)
        {
            return;
        }
        let input = text::input(input);
        let text = match input.is_empty() {
            true => input,
            false => format!("Input:\n{input}"),
        };
        self.push_tool(id, name, text, at, false);
    }

    /// What a tool returned. It is added to the message of its use, found by the id. Without a
    /// known id it becomes a message of its own.
    pub fn tool_output(
        &mut self,
        id: Option<&str>,
        name: Option<&str>,
        output: &Value,
        failed: bool,
        at: Option<String>,
    ) {
        let output = text::output(&text::returned(output));
        let output = match (output.is_empty(), failed) {
            (true, false) => String::new(),
            (true, true) => "Error".to_string(),
            (false, false) => format!("Output:\n{output}"),
            (false, true) => format!("Error:\n{output}"),
        };
        let known = id.is_some_and(|id| self.tools.contains_key(&self.hasher.hash_one(id)));
        if !known {
            if !output.is_empty() {
                self.push_tool(id, name.unwrap_or("tool"), output, at, true);
            }
            return;
        }
        // The use may have been dropped, because the chat is too long, or undone by the person.
        let Some(number) = id.and_then(|id| self.tool_entry(id)) else {
            return;
        };
        self.see(at.as_deref());
        self.add_output(number, &output);
        self.trim();
    }

    fn add_output(&mut self, number: usize, output: &str) {
        let in_first = number < self.first.len();
        // The first half never drops a message, so it must not grow without end.
        let full = in_first && self.first_size + output.len() > self.limits.text;
        let output = match full {
            true => "Output left out by Mytopus, because this chat is very long.",
            false => output,
        };
        let Some(entry) = self.entry(number).filter(|entry| !entry.answered) else {
            return;
        };
        entry.answered = true;
        if output.is_empty() {
            return;
        }
        let before = entry.size();
        if before > 0 {
            entry.message.text.push_str("\n\n");
        }
        entry.message.text.push_str(output);
        let added = entry.size() - before;
        match in_first {
            true => self.first_size += added,
            false => self.last_size += added,
        }
    }

    /// A remark by Mytopus, for example that something was left out. The same remark is not
    /// repeated.
    pub fn note(&mut self, text: &str) {
        let newest = self.last.back().or(self.first.last());
        let repeated = newest.is_some_and(|entry| {
            entry.message.tool.as_deref() == Some(OWN_NAME) && entry.message.text == text
        });
        if !repeated {
            self.push(Self::own(text.to_string()));
        }
    }

    fn own(text: String) -> Entry {
        Entry::new(Role::Tool, text, None, Some(OWN_NAME.to_string()))
    }

    /// How many messages there are so far, the dropped ones included. The next message gets
    /// this number.
    pub fn len(&self) -> usize {
        self.first.len() + self.missing + self.last.len()
    }

    /// Takes back all messages from this number on, because the person undid that part.
    pub fn undo_from(&mut self, number: usize) {
        while self.len() > number
            && let Some(entry) = self.last.pop_back()
        {
            self.last_size = self.last_size.saturating_sub(entry.size());
        }
        if self.len() > number {
            self.missing = number.saturating_sub(self.first.len());
        }
        while self.len() > number
            && let Some(entry) = self.first.pop()
        {
            self.first_size = self.first_size.saturating_sub(entry.size());
        }
    }

    /// The finished chat.
    pub fn finish(mut self) -> Chat {
        if self.missing > 0 {
            self.first.push(Self::own(format!(
                "Mytopus left out {} messages here, because this chat is very long.",
                self.missing
            )));
        }
        let entries = self.first.into_iter().chain(self.last);
        self.chat.messages = entries.map(|entry| entry.message).collect();
        self.chat.started = self.earliest.or(self.chat.started);
        self.chat.ended = self.latest.or(self.chat.ended);
        self.chat
    }

    fn push_tool(
        &mut self,
        id: Option<&str>,
        name: &str,
        text: String,
        at: Option<String>,
        answered: bool,
    ) {
        let id = id.map(|id| self.hasher.hash_one(id));
        if let Some(id) = id {
            if self.tools.len() >= MOST_IDS {
                self.tools.clear();
            }
            self.tools.insert(id, self.len());
        }
        let name = text::title(name).unwrap_or_else(|| "tool".to_string());
        self.push(Entry {
            id,
            answered,
            ..Entry::new(Role::Tool, text, at, Some(name))
        });
    }

    fn push(&mut self, entry: Entry) {
        self.see(entry.message.at.as_deref());
        let fits = self.first.len() < self.limits.messages / 2
            && self.first_size + entry.size() <= self.limits.text / 2;
        if fits && self.last.is_empty() && self.missing == 0 {
            self.first_size += entry.size();
            self.first.push(entry);
        } else {
            self.last_size += entry.size();
            self.last.push_back(entry);
            self.trim();
        }
    }

    /// Drops the oldest messages of the second half while it is too large, but never the newest.
    fn trim(&mut self) {
        while self.last.len() > 1
            && (self.last.len() > self.limits.messages / 2 || self.last_size > self.limits.text / 2)
            && let Some(entry) = self.last.pop_front()
        {
            self.last_size = self.last_size.saturating_sub(entry.size());
            self.missing += 1;
        }
    }

    /// The number of the message for a use of a tool, if that message is still there.
    fn tool_entry(&mut self, id: &str) -> Option<usize> {
        let id = self.hasher.hash_one(id);
        let number = *self.tools.get(&id)?;
        // After an undo, another message may have got the same number.
        (self.entry(number)?.id == Some(id)).then_some(number)
    }

    fn entry(&mut self, number: usize) -> Option<&mut Entry> {
        if number < self.first.len() {
            return self.first.get_mut(number);
        }
        let number = number.checked_sub(self.first.len() + self.missing)?;
        self.last.get_mut(number)
    }

    fn see(&mut self, at: Option<&str>) {
        let Some(at) = at else { return };
        if self.earliest.as_deref().is_none_or(|time| at < time) {
            self.earliest = Some(at.to_string());
        }
        if self.latest.as_deref().is_none_or(|time| at > time) {
            self.latest = Some(at.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn small(messages: usize, text: usize) -> Builder {
        let limits = Limits {
            messages,
            text,
            message: 50,
        };
        Builder::with_limits("test", "s", limits)
    }

    fn texts(chat: &Chat) -> Vec<&str> {
        chat.messages.iter().map(|m| m.text.as_str()).collect()
    }

    fn at(second: u32) -> Option<String> {
        Some(format!("2026-05-01T10:00:{second:02}Z"))
    }

    #[test]
    fn a_long_chat_keeps_its_beginning_and_its_end() {
        let mut chat = small(6, 10_000);
        for number in 0..20 {
            chat.user(&format!("m{number}"), at(number));
        }
        assert_eq!(chat.len(), 20);
        let chat = chat.finish();
        assert_eq!(
            texts(&chat),
            [
                "m0",
                "m1",
                "m2",
                "Mytopus left out 14 messages here, because this chat is very long.",
                "m17",
                "m18",
                "m19"
            ]
        );
        assert_eq!(chat.messages[3].role, Role::Tool);
        assert_eq!(chat.messages[3].tool.as_deref(), Some("mytopus"));
        assert_eq!((chat.started, chat.ended), (at(0), at(19)));
    }

    #[test]
    fn a_chat_with_too_much_text_keeps_its_beginning_and_its_end() {
        let mut chat = small(1_000, 100);
        for number in 0..30 {
            chat.assistant(&format!("{number:010}"), None);
        }
        let chat = chat.finish();
        assert_eq!(chat.messages.len(), 11);
        assert_eq!(chat.messages[4].text, "0000000004");
        assert!(chat.messages[5].text.contains("left out 20 messages"));
        assert_eq!(chat.messages[10].text, "0000000029");
    }

    #[test]
    fn a_long_message_is_shortened_in_the_middle() {
        let mut chat = small(10, 10_000);
        chat.user(&format!("start{}end", "x".repeat(500)), None);
        let chat = chat.finish();
        assert!(chat.messages[0].text.starts_with("startxxx"));
        assert!(chat.messages[0].text.contains("458 characters left out"));
        assert!(chat.messages[0].text.ends_with("xxxend"));
    }

    #[test]
    fn output_finds_its_tool() {
        let mut chat = small(100, 10_000);
        chat.tool(Some("a"), "read", &json!({"path": "x"}), at(1));
        chat.tool(Some("b"), "list", &Value::Null, at(2));
        chat.tool(Some("a"), "read again", &json!({"path": "x"}), at(3));
        chat.assistant("done", at(4));
        chat.tool_output(Some("b"), None, &json!("two files"), false, at(5));
        chat.tool_output(Some("a"), None, &json!("no such file"), true, at(6));
        chat.tool_output(Some("a"), None, &json!("twice"), false, at(7));
        chat.tool_output(Some("c"), Some("other"), &json!("lonely"), false, at(8));
        chat.tool_output(None, None, &json!(""), false, at(9));
        // The same id for another use.
        chat.tool(Some("a"), "write", &json!({"path": "y"}), at(10));
        chat.tool_output(Some("a"), None, &json!("written"), false, at(11));
        let chat = chat.finish();
        assert_eq!(
            texts(&chat),
            [
                "Input:\npath: x\n\nError:\nno such file",
                "Output:\ntwo files",
                "done",
                "Output:\nlonely",
                "Input:\npath: y\n\nOutput:\nwritten",
            ]
        );
        assert_eq!(chat.messages[3].tool.as_deref(), Some("other"));
        assert_eq!(chat.ended, at(11));
    }

    #[test]
    fn output_of_a_dropped_or_undone_tool_goes_nowhere() {
        let mut chat = small(4, 10_000);
        chat.user("one", None);
        chat.user("two", None);
        chat.tool(Some("dropped"), "t", &Value::Null, None);
        for _ in 0..5 {
            chat.user("more", None);
        }
        chat.tool_output(Some("dropped"), None, &json!("out"), false, None);
        chat.tool(Some("undone"), "t", &Value::Null, None);
        chat.undo_from(chat.len() - 1);
        chat.user("instead", None);
        chat.tool_output(Some("undone"), None, &json!("out"), false, None);
        let chat = chat.finish();
        assert_eq!(texts(&chat)[..2], ["one", "two"]);
        assert_eq!(texts(&chat)[3..], ["more", "instead"]);
    }

    #[test]
    fn many_outputs_cannot_fill_the_memory() {
        let mut chat = small(1_000, 5_000);
        for number in 0..400 {
            chat.tool(Some(&number.to_string()), "t", &Value::Null, None);
        }
        for number in 0..400 {
            let output = json!("x".repeat(1_000));
            chat.tool_output(Some(&number.to_string()), None, &output, false, None);
        }
        let chat = chat.finish();
        assert_eq!(chat.messages.len(), 400);
        let size: usize = chat.messages.iter().map(|m| m.text.len()).sum();
        assert!(size < 40_000, "{size}");
        assert!(chat.messages[399].text.contains("left out by Mytopus"));
    }

    #[test]
    fn undo_reaches_every_part_of_a_chat() {
        let build = |undo: usize| {
            let mut chat = small(6, 10_000);
            for number in 0..10 {
                chat.user(&format!("m{number}"), None);
            }
            chat.undo_from(undo);
            assert_eq!(chat.len(), undo.min(10));
            chat.user("new", None);
            texts(&chat.finish()).join(",")
        };
        let gap = |count| {
            format!("Mytopus left out {count} messages here, because this chat is very long.")
        };
        assert_eq!(build(99), format!("m0,m1,m2,{},m8,m9,new", gap(5)));
        assert_eq!(build(8), format!("m0,m1,m2,{},m7,new", gap(4)));
        assert_eq!(build(5), format!("m0,m1,m2,{},new", gap(2)));
        assert_eq!(build(3), "m0,m1,m2,new");
        assert_eq!(build(1), "m0,new");
        assert_eq!(build(0), "new");
    }

    #[test]
    fn empty_messages_are_not_added() {
        let mut chat = small(10, 1_000);
        chat.user(" \n", None);
        chat.assistant("<!-- mytopus:start -->facts<!-- mytopus:end -->", None);
        chat.note("something is missing");
        chat.note("something is missing");
        assert_eq!(chat.finish().messages.len(), 1);
    }

    #[test]
    fn facts_about_the_chat() {
        let mut chat = small(10, 1_000);
        chat.title("First");
        chat.title("  ");
        chat.folder("");
        chat.folder("/home/سارة/project");
        chat.folder("/elsewhere");
        chat.times(at(3), None);
        chat.times(None, at(9));
        let chat = chat.finish();
        assert_eq!(chat.title.as_deref(), Some("First"));
        assert_eq!(chat.folder.as_deref(), Some("/home/سارة/project"));
        assert_eq!((chat.started, chat.ended), (at(3), at(9)));
    }
}
