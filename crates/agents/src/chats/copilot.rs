//! Chats of the GitHub Copilot command line: `session-state/<session>/events.jsonl` below
//! `~/.copilot`, in older versions `session-state/<session>.jsonl`.
//!
//! GitHub documents the place. The events are described by the code of its official library
//! `github/copilot-sdk`. The small file `workspace.yaml` with the title is only known from other
//! programs that read it. Chats in the Copilot window of an editor are stored elsewhere and are
//! not covered.

use std::path::Path;

use mytopus_core::chat::Chat;
use serde_json::Value;

use super::builder::Builder;
use super::lines::{self, Collector, Seen};
use super::text::{is_set, text_at};
use super::{files, time};
use crate::{AgentError, ChatReader, ChatRef, Machine};

pub struct Copilot;

const AGENT: &str = "copilot";
const EVENTS: &str = "events.jsonl";
const WORKSPACE: &str = "workspace.yaml";

impl ChatReader for Copilot {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let base = machine.dir("COPILOT_HOME", ".copilot");
        let Some(sessions) = files::below(&base, &["session-state"])? else {
            return Ok(Vec::new());
        };
        let mut chats: Vec<ChatRef> = Vec::new();
        let mut old = Vec::new();
        for entry in files::entries(&sessions) {
            if !entry.is_folder {
                let session = entry.name.strip_suffix(".jsonl");
                old.extend(session.and_then(|session| files::chat(session, &entry.path)));
            } else if let Some(mut chat) = files::chat(&entry.name, &entry.path.join(EVENTS)) {
                if let Some(stamp) = files::stamp(&entry.path.join(WORKSPACE)) {
                    chat.stamp = format!("{}-{stamp}", chat.stamp);
                }
                chats.push(chat);
            }
        }
        // A chat that was moved to the new layout can still have its old file.
        old.retain(|old| !chats.iter().any(|chat| chat.session == old.session));
        chats.extend(old);
        chats.retain(|chat| is_own(&base, &chat.path));
        Ok(chats)
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let base = machine.dir("COPILOT_HOME", ".copilot");
        let mut reading = Reading {
            chat: Builder::new(AGENT, &chat.session),
            seen: Seen::default(),
        };
        if chat.path.ends_with(EVENTS) {
            let facts = files::read_small(&base, &chat.path.with_file_name(WORKSPACE), 1024 * 1024);
            let facts = String::from_utf8_lossy(&facts.unwrap_or_default()).into_owned();
            // `summary` is the older name. A title in the chat itself is newer than both.
            let title = yaml_value(&facts, "name").or_else(|| yaml_value(&facts, "summary"));
            reading.chat.title(&title.unwrap_or_default());
        }
        lines::read(&base, &chat.path, &mut reading)?;
        Ok(reading.chat.finish())
    }
}

/// Whether the person had this chat, and not one agent with another. The first line says so.
fn is_own(base: &Path, path: &Path) -> bool {
    let start = lines::first(base, path).unwrap_or(Value::Null);
    text_at(&start, "/data/detachedFromSpawningParentSessionId").is_none()
}

/// The text of a field at the outermost level of a simple YAML file. Only the forms are
/// understood in which a program writes a short text. Anything else counts as no text.
fn yaml_value(yaml: &str, name: &str) -> Option<String> {
    let mut lines = yaml.lines();
    let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
    let value = value.trim();
    if value.starts_with(['|', '>']) {
        // The text follows in the next lines, which are indented.
        let text: Vec<&str> = lines
            .take_while(|line| line.starts_with(' ') || line.trim().is_empty())
            .map(str::trim)
            .collect();
        return Some(text.join(" "));
    }
    if value.starts_with('"') {
        // Text in double quotes is written almost as in JSON.
        return serde_json::from_str(value).ok();
    }
    if let Some(value) = value.strip_prefix('\'') {
        return Some(value.strip_suffix('\'')?.replace("''", "'"));
    }
    let is_plain = !value.starts_with(['[', '{', '&', '*', '!', '#', '~']) && value != "null";
    is_plain.then(|| value.to_string())
}

struct Reading {
    chat: Builder,
    /// The message number at the time of each event, in case the person goes back to it.
    seen: Seen,
}

impl Collector for Reading {
    fn take(&mut self, line: &Value) -> bool {
        let (Some(kind), Some(data)) = (text_at(line, "/type"), line.get("data")) else {
            return false;
        };
        if let Some(id) = text_at(line, "/id")
            && !self.seen.add(id, self.chat.len())
        {
            return true;
        }
        // Events of subagents, and events that are only shown for a moment.
        let is_other = text_at(line, "/agentId").is_some()
            || text_at(data, "/parentToolCallId").is_some()
            || is_set(line, "/ephemeral");
        if is_other {
            return true;
        }
        let at = line.get("timestamp").and_then(time::from_value);
        match kind {
            "session.start" => {
                let started = data.get("startTime").and_then(time::from_value);
                self.chat.times(started, None);
                self.folder(data);
            }
            "session.resume" => self.folder(data),
            "session.title_changed" => {
                self.chat.title(text_at(data, "/title").unwrap_or_default());
            }
            "user.message" => self.typed(data, at),
            "assistant.message" => self.answer(data, at),
            "tool.execution_start" => self.call(data, "/toolName", at),
            "tool.execution_complete" => self.result(data, at),
            "session.snapshot_rewind" => {
                let event = text_at(data, "/upToEventId").and_then(|id| self.seen.get(id));
                if let Some(number) = event {
                    self.chat.undo_from(number);
                }
            }
            // Statistics, settings, and what the program tells the model.
            _ => {}
        }
        true
    }

    fn chat(&mut self) -> &mut Builder {
        &mut self.chat
    }
}

impl Reading {
    fn folder(&mut self, data: &Value) {
        if let Some(folder) = text_at(data, "/context/cwd") {
            self.chat.folder(folder);
        }
    }

    fn typed(&mut self, data: &Value, at: Option<String>) {
        // Skills, commands and automatic continuations also create such events.
        let by_program = text_at(data, "/source").is_some_and(|source| source != "user")
            || is_set(data, "/isAutopilotContinuation")
            || is_set(data, "/agentAuthored");
        if by_program {
            return;
        }
        let text = text_at(data, "/content").unwrap_or_default();
        let files = data.get("attachments").and_then(Value::as_array);
        match files.is_some_and(|files| !files.is_empty()) && text.trim().is_empty() {
            true => self.chat.user("[file]", at),
            false => self.chat.user(text, at),
        }
    }

    fn answer(&mut self, data: &Value, at: Option<String>) {
        let text = text_at(data, "/content").unwrap_or_default();
        self.chat.assistant(text, at.clone());
        let calls = data.get("toolRequests").and_then(Value::as_array);
        for call in calls.into_iter().flatten() {
            self.call(call, "/name", at.clone());
        }
    }

    /// Each use of a tool is written down twice, as a wish of the assistant and when it starts.
    fn call(&mut self, call: &Value, name: &str, at: Option<String>) {
        let id = text_at(call, "/toolCallId");
        let name = text_at(call, name).unwrap_or("tool");
        let input = call.get("arguments").unwrap_or(&Value::Null);
        self.chat.tool(id, name, input, at);
    }

    fn result(&mut self, data: &Value, at: Option<String>) {
        let id = text_at(data, "/toolCallId");
        let failed = data.get("success").and_then(Value::as_bool) == Some(false);
        let output = data
            .pointer("/result/content")
            .or(data.pointer("/result/detailedContent"))
            .or(data.pointer("/error/message"));
        let output = output.unwrap_or(&Value::Null);
        self.chat.tool_output(id, None, output, failed, at);
    }
}

#[cfg(test)]
mod tests {
    use super::yaml_value;

    #[test]
    fn simple_yaml_is_understood() {
        let yaml = "id: 1\nname: Holiday: plan\nname2: x\nquoted: \"a \\\"b\\\" ü\"\nsingle: 'it''s'\n\
                    block: |-\n  one\n  two\nnested:\n  name: no\nlist: [a]\nnothing: null\nempty:";
        let value = |name| yaml_value(yaml, name);
        assert_eq!(value("name").as_deref(), Some("Holiday: plan"));
        assert_eq!(value("quoted").as_deref(), Some("a \"b\" ü"));
        assert_eq!(value("single").as_deref(), Some("it's"));
        assert_eq!(value("block").as_deref(), Some("one two"));
        assert_eq!(value("list"), None);
        assert_eq!(value("nothing"), None);
        assert_eq!(value("missing"), None);
        assert_eq!(value("empty").as_deref(), Some(""));
    }
}
