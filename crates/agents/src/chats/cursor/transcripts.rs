//! The text files of Cursor: `projects/<folder>/agent-transcripts/<chat>/<chat>.jsonl`, one message
//! per line. They have neither a title nor what the tools returned, so they are only used for
//! chats that are nowhere else.
//!
//! The first versions wrote `.txt` files instead. In those, nothing tells for sure where a message
//! of the person ends, so they are not read.

use std::path::Path;

use mytopus_core::chat::Chat;
use serde_json::Value;

use super::{AGENT, Found};
use crate::chats::builder::Builder;
use crate::chats::lines::{self, Collector};
use crate::chats::text::{self, is_set, text_at};
use crate::chats::{files, time};
use crate::{AgentError, ChatRef};

pub fn list(base: &Path) -> Result<Found, AgentError> {
    let mut found = Found::default();
    let Some(projects) = files::below(base, &["projects"])? else {
        return Ok(found);
    };
    let entries: Vec<_> = files::folders(files::entries(&projects))
        .flat_map(|project| files::entries(&project.path.join("agent-transcripts")))
        .collect();
    for place in files::find(&entries, |entry| Some(list_in(entry))) {
        found.chats.extend(place.chats);
        found.subagents.extend(place.subagents);
    }
    found.chats = files::newest(found.chats);
    Ok(found)
}

/// What is in one entry of `agent-transcripts`: a chat, or a folder with a chat and those of its
/// subagents.
fn list_in(entry: &files::Entry) -> Found {
    let mut found = Found::default();
    if !entry.is_folder {
        found.chats.extend(chat(entry));
        return found;
    }
    for entry in files::entries(&entry.path) {
        if !entry.is_folder {
            found.chats.extend(chat(&entry));
        } else if entry.name == "subagents" {
            let subagents = files::entries(&entry.path);
            let ids = subagents.iter().filter_map(|subagent| {
                let name = subagent.name.as_str();
                subagent.is_folder.then_some(name).or(session_of(name))
            });
            found.subagents.extend(ids.map(ToString::to_string));
        }
    }
    found
}

fn chat(file: &files::Entry) -> Option<ChatRef> {
    files::chat(session_of(&file.name)?, &file.path)
}

fn session_of(name: &str) -> Option<&str> {
    name.strip_suffix(".jsonl")
}

pub fn read(base: &Path, chat: &ChatRef) -> Result<Chat, AgentError> {
    let mut reading = Reading {
        chat: Builder::new(AGENT, &chat.session),
    };
    lines::read(base, &chat.path, &mut reading)?;
    Ok(reading.chat.finish())
}

struct Reading {
    chat: Builder,
}

impl Collector for Reading {
    fn take(&mut self, line: &Value) -> bool {
        match (text_at(line, "/role"), line.pointer("/message/content")) {
            (Some(role), Some(content)) => add(&mut self.chat, role, content, false),
            _ => text_at(line, "/type") == Some("turn_ended"),
        }
    }

    fn chat(&mut self) -> &mut Builder {
        &mut self.chat
    }
}

/// Adds a message in the form in which the AI model got it or wrote it. The command line stores
/// the same form in its database. Returns `false` if it is not known who wrote it.
pub fn add(chat: &mut Builder, role: &str, content: &Value, failed: bool) -> bool {
    match role {
        "user" => typed(chat, content),
        "assistant" => match content {
            Value::Array(blocks) => {
                for block in blocks {
                    answer(chat, block);
                }
            }
            _ => chat.assistant(without_mark(content.as_str().unwrap_or_default()), None),
        },
        "tool" => {
            for block in content.as_array().into_iter().flatten() {
                let output = block.get("result").or(block.get("content"));
                let failed = failed || is_set(block, "/isError") || is_set(block, "/is_error");
                chat.tool_output(
                    text_at(block, "/toolCallId").or(text_at(block, "/tool_use_id")),
                    text_at(block, "/toolName"),
                    output.unwrap_or(&Value::Null),
                    failed,
                    None,
                );
            }
        }
        // Instructions by the program.
        "system" => {}
        _ => return false,
    }
    true
}

/// Everything outside of `<user_query>` was added by the program: the time, facts about the
/// computer, rules, and summaries.
fn typed(chat: &mut Builder, content: &Value) {
    let text = text::blocks(content).join("\n");
    let Some(words) = text::inside(&text, "user_query") else {
        return;
    };
    let at = text::inside(&text, "timestamp").and_then(|time| time::from_words(&time));
    match text::attachment(content) {
        Some(attachment) if words.trim().is_empty() => chat.user(attachment, at),
        _ => chat.user(&words, at),
    }
}

fn answer(chat: &mut Builder, block: &Value) {
    let get = |name| block.get(name).unwrap_or(&Value::Null);
    match text_at(block, "/type") {
        Some("text") => {
            let text = text_at(block, "/text").unwrap_or_default();
            chat.assistant(without_mark(text), None);
        }
        Some("tool-call") => {
            let name = text_at(block, "/toolName").unwrap_or("tool");
            chat.tool(text_at(block, "/toolCallId"), name, get("args"), None);
        }
        Some("tool_use") => {
            let name = text_at(block, "/name").unwrap_or("tool");
            chat.tool(text_at(block, "/id"), name, get("input"), None);
        }
        // Hidden reasoning, and kinds that are not known.
        _ => {}
    }
}

/// Cursor writes this mark where it took out hidden reasoning.
fn without_mark(text: &str) -> &str {
    let text = text.trim();
    match text.strip_suffix("[REDACTED]") {
        Some(rest) if rest.is_empty() || rest.ends_with('\n') => rest,
        _ => text,
    }
}
