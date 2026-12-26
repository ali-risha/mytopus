//! Chats of OpenCode: the database `opencode.db` in `~/.local/share/opencode`, on every system.
//!
//! What is known about it comes from the documentation and the source code of OpenCode itself,
//! `anomalyco/opencode`. There are three formats: the tables of the newest version, the tables
//! before them, and single JSON files in the folder `storage` from before there was a database.

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use mytopus_core::chat::Chat;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use super::builder::Builder;
use super::database::{self, Database};
use super::text::{is_set, text_at};
use super::{files, lines, time};
use crate::{AgentError, ChatReader, ChatRef, Machine};

pub struct OpenCode;

const AGENT: &str = "opencode";

/// Most messages and parts of messages in one chat.
const MOST_PARTS: usize = 2_000_000;
/// How much text of one message is put together, in bytes. Far less than that is kept.
const MOST_TEXT: usize = 64 * 1024 * 1024;
/// Largest JSON file of the oldest format.
const LARGEST_FILE: u64 = 64 * 1024 * 1024;

impl ChatReader for OpenCode {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let paths = databases(machine);
        if paths.is_empty() {
            return list_files(&folder(machine));
        }
        files::gather(paths.iter().map(|path| {
            let found = database::read(parent(path), path, |database| list_in(database, path))?;
            found.ok_or_else(|| files::unknown(path, "none of its tables is known"))
        }))
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        if chat.path.extension().is_some_and(|end| end == "json") {
            return read_files(&folder(machine), chat);
        }
        if !databases(machine).contains(&chat.path) {
            return Err(files::unknown(&chat.path, "it is not the agent's database"));
        }
        let found = database::read(parent(&chat.path), &chat.path, |database| {
            for tables in [&NEW, &OLD] {
                let mut builder = Builder::new(AGENT, &chat.session);
                if tables.read(database, &chat.session, &mut builder)? {
                    return Ok(Some(builder.finish()));
                }
            }
            Ok(None)
        })?;
        // The person deleted the chat since it was listed.
        found.ok_or_else(|| AgentError::Changed(chat.path.clone()))
    }
}

fn folder(machine: &Machine) -> PathBuf {
    let data = machine.dir("XDG_DATA_HOME", ".local/share");
    data.join("opencode")
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// The databases that exist. A person can choose another place, and versions for testing use a
/// database of their own.
fn databases(machine: &Machine) -> Vec<PathBuf> {
    let folder = folder(machine);
    let paths = match machine.var("OPENCODE_DB") {
        Some(":memory:") => Vec::new(),
        Some(path) => vec![folder.join(path)],
        None => vec![folder.join("opencode.db"), folder.join("opencode-next.db")],
    };
    let exists = |path: &PathBuf| files::changed(path).is_some();
    paths.into_iter().filter(exists).collect()
}

/// The names of the tables in one format.
struct Tables {
    sessions: &'static str,
    messages: &'static str,
    parts: &'static str,
    /// In which order messages (`m`) and their parts (`p`) belong.
    order: &'static str,
    /// Columns that this order needs.
    message_columns: &'static [&'static str],
    part_columns: &'static [&'static str],
    begin: fn(&mut Builder, &Message) -> Parts,
}

const NEW: Tables = Tables {
    sessions: "session_v2",
    messages: "session_message",
    parts: "session_part",
    order: "m.seq, p.ordinal",
    message_columns: &["id", "session_id", "type", "seq", "data"],
    part_columns: &["message_id", "ordinal", "data"],
    begin: begin_new,
};

const OLD: Tables = Tables {
    sessions: "session",
    messages: "message",
    parts: "part",
    order: "m.time_created, m.id, p.id",
    message_columns: &["id", "session_id", "time_created", "data"],
    part_columns: &["id", "message_id", "data"],
    begin: begin_old,
};

struct Message {
    kind: String,
    data: Value,
    at: Option<String>,
}

/// What to do with the parts of a message. They are read one by one, because all together could
/// be too large for the memory.
enum Parts {
    /// Of something the person wrote: the texts, and a mark for the first picture or file.
    Typed {
        text: String,
        file: Option<&'static str>,
    },
    Answered,
    /// Everything is in the message itself, or it is not kept.
    Ignored,
}

/// All chats in a database, or `None` if it has no table that is known.
fn list_in(database: &Database, path: &Path) -> rusqlite::Result<Option<Vec<ChatRef>>> {
    let mut chats = Vec::new();
    let mut seen = HashSet::new();
    let mut is_known = false;
    for tables in [&NEW, &OLD] {
        if !tables.exist(database)? {
            continue;
        }
        is_known = true;
        let changed = ("max", "time_updated");
        let messages = database.counts(tables.messages, "session_id", &[changed])?;
        let parts = database.counts(tables.parts, "session_id", &[])?;
        let columns = database.columns(tables.sessions)?;
        let query = format!(
            "SELECT {}, {}, {}, {}, {} FROM \"{}\" ORDER BY id LIMIT {}",
            columns.id("id"),
            columns.get("parent_id"),
            columns.get("title"),
            columns.get("time_updated"),
            columns.get("revert"),
            tables.sessions,
            database::MOST_CHATS
        );
        database.each(&query, [], |row| {
            let session = database::text(row, 0).unwrap_or_default();
            // Subagents have a parent. A chat without messages was never used. While the program
            // moves its chats to the newest format, a chat can be in both.
            let is_own = database::text(row, 1).is_none();
            if let Some(messages) = messages.get(&session).filter(|_| is_own)
                && files::is_session(&session)
                && seen.insert(session.clone())
            {
                let parts = parts.get(&session).map_or("", String::as_str);
                let stamp = format!("{} {messages} {parts}", database::stamp(row));
                chats.push(ChatRef {
                    session,
                    path: path.to_path_buf(),
                    stamp: files::fingerprint(stamp.as_bytes()),
                });
            }
            Ok(())
        })?;
    }
    let is_empty = !is_known && database.is_empty()?;
    Ok((is_known || is_empty).then_some(chats))
}

impl Tables {
    fn exist(&self, database: &Database) -> rusqlite::Result<bool> {
        Ok(database.columns(self.sessions)?.have(&["id"])
            && database.columns(self.messages)?.have(self.message_columns))
    }

    /// Reads a chat. Returns `false` if it is not in these tables.
    fn read(
        &self,
        database: &Database,
        session: &str,
        chat: &mut Builder,
    ) -> rusqlite::Result<bool> {
        if !self.exist(database)? {
            return Ok(false);
        }
        let columns = database.columns(self.sessions)?;
        let query = format!(
            "SELECT {}, {}, {}, {}, {} FROM \"{}\" WHERE id = ?1",
            columns.get("title"),
            columns.get("directory"),
            columns.get("time_created"),
            columns.get("time_updated"),
            columns.get("revert"),
            self.sessions
        );
        let undone = database.one(&query, [session], |row| {
            chat.title(&database::text(row, 0).unwrap_or_default());
            chat.folder(&database::text(row, 1).unwrap_or_default());
            chat.times(database::time_of(row, 2), database::time_of(row, 3));
            // The person took back this message and all that follow.
            let undone = database::json(row, 4);
            Ok(undone.and_then(|undone| Some(text_at(&undone, "/messageID")?.to_string())))
        })?;
        let Some(undone) = undone else {
            return Ok(false);
        };

        // First only the order, then the content piece by piece, because it can be large.
        let has_parts = database.columns(self.parts)?.have(self.part_columns);
        let query = match has_parts {
            true => format!(
                "SELECT m.rowid, p.rowid, m.id FROM \"{}\" m
                 LEFT JOIN \"{}\" p ON p.message_id = m.id
                 WHERE m.session_id = ?1 ORDER BY {} LIMIT {MOST_PARTS}",
                self.messages, self.parts, self.order
            ),
            false => format!(
                "SELECT rowid, NULL, id FROM \"{}\" m WHERE session_id = ?1
                 ORDER BY {} LIMIT {MOST_PARTS}",
                self.messages,
                self.order.split(", p.").next().unwrap_or("rowid")
            ),
        };
        let mut order: Vec<(i64, Option<i64>)> = Vec::new();
        let mut is_over = false;
        database.each(&query, [session], |row| {
            is_over = is_over || (undone.is_some() && database::text(row, 2) == undone);
            if !is_over {
                order.push((row.get(0)?, row.get(1)?));
            }
            Ok(())
        })?;

        let columns = database.columns(self.messages)?;
        let message_query = format!(
            "SELECT {}, {}, {} FROM \"{}\" WHERE rowid = ?1",
            columns.get("type"),
            columns.get("data"),
            columns.get("time_created"),
            self.messages
        );
        let part_query = format!(
            "SELECT {}, rowid FROM \"{}\" WHERE rowid = ?1",
            database::limited("data"),
            self.parts
        );
        for rows in order.chunk_by(|a, b| a.0 == b.0) {
            let Some((number, _)) = rows.first() else {
                continue;
            };
            let message = database.one(&message_query, [number], |row| {
                Ok(Message {
                    kind: database::text(row, 0).unwrap_or_default(),
                    data: database::json(row, 1).unwrap_or(Value::Null),
                    at: database::time_of(row, 2),
                })
            })?;
            let Some(message) = message else { continue };
            let mut parts = (self.begin)(chat, &message);
            for part in rows.iter().filter_map(|(_, part)| *part) {
                if matches!(parts, Parts::Ignored) {
                    break;
                }
                let part = database.one(&part_query, [part], |row| Ok(database::json(row, 0)))?;
                parts.add(chat, &message, &part.flatten().unwrap_or(Value::Null));
            }
            parts.end(chat, &message);
        }
        Ok(true)
    }
}

/// Adds what is in a message of the newest format itself. Its kind is stored beside it.
fn begin_new(chat: &mut Builder, message: &Message) -> Parts {
    let data = &message.data;
    let at = || message.at.clone();
    match message.kind.as_str() {
        "user" => {
            let text = text_at(data, "/text").unwrap_or_default();
            let files = data.get("files").and_then(Value::as_array);
            match files.and_then(|files| files.first()) {
                Some(file) if text.trim().is_empty() => chat.user(attachment(file), at()),
                _ => chat.user(text, at()),
            }
        }
        "assistant" => {
            let mut parts = Parts::Answered;
            let inline = data.get("content").and_then(Value::as_array);
            for part in inline.into_iter().flatten() {
                parts.add(chat, message, part);
            }
            return parts;
        }
        // A command that the person ran in the chat.
        "shell" => {
            let output = data.pointer("/output/output").unwrap_or(&Value::Null);
            let command = data.get("command").unwrap_or(&Value::Null);
            let id = format!("shell {}", chat.len());
            chat.tool(Some(&id), "shell", command, at());
            chat.tool_output(Some(&id), None, output, false, at());
        }
        // Reminders, instructions, summaries, and changes of settings.
        _ => {}
    }
    Parts::Ignored
}

/// In the older formats, everything is in the parts of a message.
fn begin_old(_: &mut Builder, message: &Message) -> Parts {
    match text_at(&message.data, "/role") {
        Some("user") => Parts::Typed {
            text: String::new(),
            file: None,
        },
        // A summary of the chat for the model is marked as such.
        Some("assistant") if !is_set(&message.data, "/summary") => Parts::Answered,
        _ => Parts::Ignored,
    }
}

impl Parts {
    fn add(&mut self, chat: &mut Builder, message: &Message, part: &Value) {
        match self {
            Self::Typed { text, file } => match text_at(part, "/type") {
                Some("text") if !is_set(part, "/synthetic") && !is_set(part, "/ignored") => {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    if text.len() <= MOST_TEXT {
                        text.push_str(text_at(part, "/text").unwrap_or_default());
                    }
                }
                Some("file") => *file = file.or(Some(attachment(part))),
                _ => {}
            },
            Self::Answered => answer_part(chat, part, message.at.clone()),
            Self::Ignored => {}
        }
    }

    fn end(self, chat: &mut Builder, message: &Message) {
        if let Self::Typed { text, file } = self {
            let mark = file.filter(|_| text.trim().is_empty());
            chat.user(mark.unwrap_or(&text), message.at.clone());
        }
    }
}

fn attachment(file: &Value) -> &'static str {
    match text_at(file, "/mime").is_some_and(|kind| kind.starts_with("image/")) {
        true => "[picture]",
        false => "[file]",
    }
}

/// Part of an answer: text, the use of a tool, or something that is not kept, such as hidden
/// reasoning.
fn answer_part(chat: &mut Builder, part: &Value, at: Option<String>) {
    let started = ["/state/time/start", "/time/start"]
        .iter()
        .find_map(|place| time::from_value(part.pointer(place)?));
    let at = started.or(at);
    match text_at(part, "/type") {
        Some("text") if !is_set(part, "/synthetic") => {
            chat.assistant(text_at(part, "/text").unwrap_or_default(), at);
        }
        Some("tool") => {
            let name = text_at(part, "/tool").or(text_at(part, "/name"));
            let state = part.get("state").unwrap_or(&Value::Null);
            let get = |name| state.get(name).filter(|value| !value.is_null());
            // Some models give several uses the same id, so the place in the chat is used.
            let id = format!("tool {}", chat.len());
            let input = get("input").unwrap_or(&Value::Null);
            chat.tool(Some(&id), name.unwrap_or("tool"), input, at.clone());
            let (output, failed) = match text_at(state, "/status") {
                Some("completed") => (get("output").or(get("content")), false),
                Some("error") => (get("error"), true),
                _ => return,
            };
            chat.tool_output(Some(&id), None, output.unwrap_or(&Value::Null), failed, at);
        }
        _ => {}
    }
}

/// The only fact that counts for the list: the chat of a subagent has a parent. The others are
/// skipped, because some versions also kept every change of the person's files among them.
#[derive(Deserialize)]
struct Origin {
    #[serde(rename = "parentID")]
    parent: Option<IgnoredAny>,
}

/// Lists chats of the oldest format. Each has a file with facts, such as its title and folder.
fn list_files(base: &Path) -> Result<Vec<ChatRef>, AgentError> {
    let Some(projects) = files::below(base, &["storage", "session"])? else {
        return Ok(Vec::new());
    };
    let messages = base.join("storage/message");
    let entries: Vec<_> = files::folders(files::entries(&projects))
        .flat_map(|project| files::entries(&project.path))
        .collect();
    Ok(files::find(&entries, |entry| {
        let session = entry.name.strip_suffix(".json")?;
        let mut chat = files::chat(session, &entry.path)?;
        // Every message has a file, which is written again when the answer is complete.
        let messages = files::entries(&messages.join(session));
        let newest = files::stamp(&messages.last()?.path);
        chat.stamp = format!("{}-{}-{newest:?}", chat.stamp, messages.len());
        // As in `lines::first`, the way to the file is not checked a second time.
        let facts = File::open(&chat.path).ok()?;
        let facts = BufReader::new(facts.take(LARGEST_FILE));
        let origin: Origin = serde_json::from_reader(facts).ok()?;
        origin.parent.is_none().then_some(chat)
    }))
}

fn read_files(base: &Path, chat: &ChatRef) -> Result<Chat, AgentError> {
    files::check(base, &chat.path)?;
    let facts = json_file(base, &chat.path)
        .filter(|facts| text_at(facts, "/id") == Some(&chat.session))
        .ok_or_else(|| files::unknown(&chat.path, "nothing in it looks like a chat"))?;
    let mut builder = Builder::new(AGENT, &chat.session);
    builder.title(text_at(&facts, "/title").unwrap_or_default());
    builder.folder(text_at(&facts, "/directory").unwrap_or_default());
    let time = |data: &Value, place| data.pointer(place).and_then(time::from_value);
    builder.times(time(&facts, "/time/created"), time(&facts, "/time/updated"));
    let undone = text_at(&facts, "/revert/messageID");

    // First only the order, then the content piece by piece, because it can be large.
    let folder = base.join("storage/message").join(&chat.session);
    let messages = files::entries(&folder).into_iter();
    let mut messages: Vec<(u64, files::Entry)> = messages
        .map(|entry| {
            let data = json_file(base, &entry.path).unwrap_or(Value::Null);
            let created = data.pointer("/time/created").and_then(Value::as_u64);
            (created.unwrap_or(0), entry)
        })
        .collect();
    messages.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    for (_, entry) in messages {
        let Some(id) = entry.name.strip_suffix(".json") else {
            continue;
        };
        if undone == Some(id) {
            break;
        }
        let data = json_file(base, &entry.path).unwrap_or(Value::Null);
        let message = Message {
            kind: String::new(),
            at: time(&data, "/time/created"),
            data,
        };
        let mut parts = begin_old(&mut builder, &message);
        for entry in files::entries(&base.join("storage/part").join(id)) {
            let part = json_file(base, &entry.path).unwrap_or(Value::Null);
            parts.add(&mut builder, &message, &part);
        }
        parts.end(&mut builder, &message);
    }
    Ok(builder.finish())
}

fn json_file(base: &Path, path: &Path) -> Option<Value> {
    lines::parse(&files::read_small(base, path, LARGEST_FILE)?)
}
