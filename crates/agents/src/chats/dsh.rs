//! Chats of dsh (DeepSeek Harness): `sessions/<folder>/<session>/session.v4.jsonl.zstd` below
//! `~/.dsh`, one JSON object per line, packed in small pieces that follow each other.
//!
//! What is known about the format comes from the source code of the program itself,
//! `deepseek-ai/deepseek-harness`. Its other way to store chats, a database that has to be
//! switched on in the settings, is not supported.

use std::path::Path;

use mytopus_core::chat::Chat;
use serde_json::Value;

use super::builder::Builder;
use super::lines::{self, Collector};
use super::text::{self, is_set, text_at};
use super::{files, time};
use crate::{AgentError, ChatReader, ChatRef, Machine};

pub struct Dsh;

const AGENT: &str = "dsh";

impl ChatReader for Dsh {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let base = machine.dir("DSH_HOME", ".dsh");
        let Some(sessions) = files::below(&base, &["sessions"])? else {
            return Ok(Vec::new());
        };
        let folders: Vec<_> = files::folders(files::entries(&sessions))
            .flat_map(|project| files::folders(files::entries(&project.path)))
            // Being deleted at this moment.
            .filter(|folder| !folder.name.contains("~deleting-"))
            .collect();
        Ok(files::newest(files::find(&folders, |folder| {
            let session = decoded(&folder.name).unwrap_or_else(|| folder.name.clone());
            let chat = newest_format(&session, &files::entries(&folder.path))?;
            is_own(&chat.path).then_some(chat)
        })))
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let base = machine.dir("DSH_HOME", ".dsh");
        let mut reading = Reading {
            chat: Builder::new(AGENT, &chat.session),
        };
        lines::read(&base, &chat.path, &mut reading)?;
        Ok(reading.chat.finish())
    }
}

/// The id of a chat from the name of its folder, where unusual characters are written as `~`
/// and four hexadecimal digits.
fn decoded(name: &str) -> Option<String> {
    let mut parts = name.split('~');
    let mut session = parts.next()?.to_string();
    for part in parts {
        let (code, rest) = part.split_at_checked(4)?;
        session.push(char::from_u32(u32::from_str_radix(code, 16).ok()?)?);
        session.push_str(rest);
    }
    Some(session)
}

/// The file with the newest format. When the program is updated, it writes a new file and leaves
/// the old one where it is.
fn newest_format(session: &str, entries: &[files::Entry]) -> Option<ChatRef> {
    let version = |name: &str| {
        let name = name.strip_prefix("session.")?;
        let name = name.strip_suffix(".zstd").unwrap_or(name);
        if name == "jsonl" {
            return Some(0);
        }
        let version = name.strip_prefix('v')?.strip_suffix(".jsonl")?;
        version.parse::<u32>().ok()
    };
    let files = entries.iter().filter(|entry| !entry.is_folder);
    let files = files.filter_map(|file| Some((version(&file.name)?, &file.path)));
    let newest = files.max_by(|(version, path), (other_version, other_path)| {
        // The same format can be there twice, packed and not packed.
        let by_time = || files::changed(path).cmp(&files::changed(other_path));
        version.cmp(other_version).then_with(by_time)
    });
    files::chat(session, newest?.1)
}

/// Whether the person had this chat, and not one agent with another. The first line says so.
fn is_own(path: &Path) -> bool {
    let Some(header) = lines::first(path) else {
        return true;
    };
    let depth = header.get("delegationDepth").and_then(Value::as_u64);
    text_at(&header, "/origin") != Some("subagent") && depth.unwrap_or(0) == 0
}

struct Reading {
    chat: Builder,
}

impl Collector for Reading {
    fn take(&mut self, line: &Value) -> bool {
        let Some(kind) = text_at(line, "/type") else {
            return false;
        };
        if kind == "session" {
            if let Some(folder) = text_at(line, "/cwd") {
                self.chat.folder(folder);
            }
            let started = line.get("createdAt").and_then(time::from_value);
            self.chat.times(started, None);
            return line.get("id").is_some();
        }
        let Some(data) = line.get("data") else {
            return false;
        };
        // Such an event replaces what the model sees, for example by a summary. The person still
        // sees the original.
        if text_at(line, "/surfaceOp/op") == Some("replace") {
            return true;
        }
        let at = line.get("time").and_then(time::from_value);
        match kind {
            "user/message" => self.typed(data, at),
            "assistant/message" => self.answer(data, at),
            "tool/call" => self.call(data, "/callId", at),
            "tool/result" => self.result(data, at),
            "session/title" => self.chat.title(text_at(data, "/title").unwrap_or_default()),
            // Steps, statistics, and the pieces in which an answer arrived.
            _ => {}
        }
        true
    }

    fn chat(&mut self) -> &mut Builder {
        &mut self.chat
    }
}

impl Reading {
    fn typed(&mut self, data: &Value, at: Option<String>) {
        // Reminders and results of background work are stored in the same way.
        if text_at(data, "/source/kind") != Some("user") {
            return;
        }
        let content = data.get("content").unwrap_or(&Value::Null);
        let text = text::blocks(content).join("\n");
        match text::attachment(content) {
            Some(attachment) if text.trim().is_empty() => self.chat.user(attachment, at),
            _ => self.chat.user(&text, at),
        }
    }

    fn answer(&mut self, data: &Value, at: Option<String>) {
        let blocks = data.pointer("/message/content").and_then(Value::as_array);
        for block in blocks.into_iter().flatten() {
            match text_at(block, "/type") {
                Some("text") => {
                    let text = text_at(block, "/text").unwrap_or_default();
                    self.chat.assistant(text, at.clone());
                }
                // Usually written a second time, as an event of its own.
                Some("tool-call") => self.call(block, "/id", at.clone()),
                _ => {}
            }
        }
    }

    fn call(&mut self, call: &Value, id: &str, at: Option<String>) {
        let name = text_at(call, "/name").unwrap_or("tool");
        let input = call.get("arguments").unwrap_or(&Value::Null);
        self.chat.tool(text_at(call, id), name, input, at);
    }

    fn result(&mut self, data: &Value, at: Option<String>) {
        // Up to version 3, the result was packed into a block of a message.
        let old = data
            .pointer("/message/content/0")
            .filter(|block| text_at(block, "/type") == Some("tool-result"));
        let Some(result) = old.or(data.get("message")) else {
            return;
        };
        let id = text_at(result, "/toolCallId");
        let output = result.get("content").unwrap_or(&Value::Null);
        let failed = is_set(result, "/isError");
        self.chat.tool_output(id, None, output, failed, at);
    }
}
