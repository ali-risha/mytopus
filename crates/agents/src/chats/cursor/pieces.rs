//! The small databases of Cursor, each with one chat: `session.sqlite` of the newest app and
//! `store.db` of the command line.
//!
//! In both, a chat consists of pieces that refer to each other. The name of a piece is the
//! SHA-256 hash of its content. The first piece, the root, names all turns, and a turn names the
//! message of the person and the steps of the assistant. When something changes, there is a new
//! root, so turns that the person took back are no longer in it.

use std::cell::Cell;
use std::fmt::Write;
use std::path::Path;

use mytopus_core::chat::Chat;
use serde_json::{Value, json};

use super::tools::Use;
use super::{AGENT, Found, transcripts};
use crate::chats::builder::Builder;
use crate::chats::database::{self, Database};
use crate::chats::lines;
use crate::chats::protobuf::Message;
use crate::chats::text::{is_set, text_at};
use crate::chats::{files, time};
use crate::{AgentError, ChatRef};

pub const APP: &str = "session.sqlite";
pub const COMMAND_LINE: &str = "store.db";
/// A small file beside the database, with the title and other facts.
const FACTS: &str = "meta.json";

/// Bytes in the name of a piece.
const NAME: usize = 32;
/// How much is read for one chat. The same piece can be named again and again, so a small hostile
/// database could otherwise keep Mytopus busy forever.
const MOST_PIECES: usize = 200_000;
const MOST_BYTES: usize = 1024 * 1024 * 1024;

const INCOMPLETE: &str = "Mytopus could not find a part of this chat.";

/// The chats of the newest app: `sessions/<chat>/session.sqlite`, also below `backends/<name>`
/// and `hosts/<name>`.
pub fn list_app(base: &Path) -> Result<Found, AgentError> {
    let mut found = Found::default();
    if files::below(base, &[])?.is_none() {
        return Ok(found);
    }
    let mut stores = vec![base.to_path_buf()];
    for group in ["backends", "hosts"] {
        let folders = files::folders(files::entries(&base.join(group)));
        stores.extend(folders.map(|folder| folder.path));
    }
    for store in stores {
        let folders = files::folders(files::entries(&store.join("sessions")));
        found
            .chats
            .extend(folders.filter_map(|folder| chat(&folder, APP)));
        found
            .subagents
            .extend(subagents(base, &store.join("data.sqlite"))?);
    }
    found.chats = files::newest(found.chats);
    Ok(found)
}

/// The chats of the command line: `chats/<number for the folder>/<chat>/store.db`.
pub fn list_command_line(base: &Path) -> Result<Found, AgentError> {
    let mut found = Found::default();
    if let Some(chats) = files::below(base, &["chats"])? {
        let folders = files::folders(files::entries(&chats))
            .flat_map(|project| files::folders(files::entries(&project.path)));
        let chats = folders.filter_map(|folder| chat(&folder, COMMAND_LINE));
        found.chats = files::newest(chats.collect());
    }
    Ok(found)
}

fn chat(folder: &files::Entry, name: &str) -> Option<ChatRef> {
    let path = folder.path.join(name);
    let mut chat = files::chat(&folder.name, &path)?;
    // What is new first goes to the `-wal` file.
    for other in [database::beside(&path, "-wal"), folder.path.join(FACTS)] {
        if let Some(stamp) = files::stamp(&other) {
            chat.stamp = format!("{}-{stamp}", chat.stamp);
        }
    }
    Some(chat)
}

/// Chats that an agent had with another agent. Only the app's common database knows that.
fn subagents(base: &Path, path: &Path) -> Result<Vec<String>, AgentError> {
    if files::changed(path).is_none() {
        return Ok(Vec::new());
    }
    let found = database::read(base, path, |database| {
        let mut found = Vec::new();
        if !database.columns("ItemTable")?.have(&["key", "value"]) {
            return Ok(found);
        }
        let query = format!(
            "SELECT {}, {} FROM ItemTable
             WHERE key >= 'agentHostDaemon:execConfig:' AND key < 'agentHostDaemon:execConfig;'
             LIMIT {}",
            database::id("substr(key, 28)"),
            database::limited("value"),
            database::MOST_CHATS
        );
        database.each(&query, [], |row| {
            let session = database::text(row, 0).unwrap_or_default();
            let config = database::json(row, 1).unwrap_or(Value::Null);
            let parent = text_at(&config, "/parent/parentSessionId").unwrap_or_default();
            if !parent.is_empty() && parent != session {
                found.push(session);
            }
            Ok(())
        })?;
        Ok(found)
    });
    match found {
        // A damaged database must not hide all chats. But if the app is just busy with it, it is
        // better to come back later than to take a subagent's chat for the person's.
        Err(AgentError::Unknown { .. }) => Ok(Vec::new()),
        found => found,
    }
}

pub fn read(base: &Path, chat: &ChatRef) -> Result<Chat, AgentError> {
    let facts = files::read_small(base, &chat.path.with_file_name(FACTS), 1024 * 1024);
    let facts = facts.and_then(|facts| lines::parse(&facts));
    let facts = facts.unwrap_or(Value::Null);
    let found = database::read(base, &chat.path, |database| {
        let Some(store) = Store::of(database)? else {
            return Ok(None);
        };
        let mut reading = Reading {
            chat: Builder::new(AGENT, &chat.session),
            store: &store,
            has_turns: false,
        };
        let own_facts = store.facts()?;
        reading.facts(&own_facts);
        reading.facts(&facts);
        let names = [
            text_at(&facts, "/latestRootBlobIdHex"),
            text_at(&own_facts, "/latestRootBlobId"),
        ];
        let name = names.into_iter().flatten().find(|name| !name.is_empty());
        let root = match name.and_then(|name| bytes_of(name.as_bytes())) {
            Some(name) => store.piece(&name)?,
            None => None,
        };
        let is_familiar = reading.root(root.as_deref())?;
        if store.is_used_up() {
            reading
                .chat
                .note("Mytopus left out the rest of this chat, because it is too large.");
        }
        // Without a root, the chat was only just created.
        Ok((is_familiar || name.is_none()).then(|| reading.chat.finish()))
    })?;
    found.ok_or_else(|| files::unknown(&chat.path, "nothing in it looks like a chat"))
}

/// The database of one chat.
pub struct Store<'a> {
    database: &'a Database,
    is_app: bool,
    /// Finds the value of a key.
    query: String,
    pieces_left: Cell<usize>,
    bytes_left: Cell<usize>,
}

impl<'a> Store<'a> {
    /// Nothing if it is not a database that Cursor made.
    fn of(database: &'a Database) -> rusqlite::Result<Option<Self>> {
        let kinds = [
            (true, "cursorDiskKV", "key", "value"),
            (false, "blobs", "id", "data"),
        ];
        for (is_app, table, key, value) in kinds {
            if database.is_store(table, key, value)? {
                let value = database::limited(value);
                return Ok(Some(Self {
                    database,
                    is_app,
                    query: format!("SELECT {value} FROM {table} WHERE {key} = ?1"),
                    pieces_left: Cell::new(MOST_PIECES),
                    bytes_left: Cell::new(MOST_BYTES),
                }));
            }
        }
        Ok(None)
    }

    /// The content of a piece, or nothing if it is not there.
    pub fn piece(&self, name: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
        if name.len() != NAME {
            return Ok(None);
        }
        let mut key = match self.is_app {
            true => "agentKv:blob:".to_string(),
            false => String::new(),
        };
        for byte in name {
            // Writing to a string can't fail.
            let _ = write!(key, "{byte:02x}");
        }
        self.value(&key)
    }

    fn value(&self, key: &str) -> rusqlite::Result<Option<Vec<u8>>> {
        if self.is_used_up() {
            return Ok(None);
        }
        let value = self.database.one(&self.query, [key], |row| {
            Ok(row.get_ref(0)?.as_bytes_or_null()?.map(<[u8]>::to_vec))
        })?;
        let value = value.flatten();
        self.use_up(value.as_ref().map_or(0, Vec::len));
        Ok(value)
    }

    fn use_up(&self, bytes: usize) {
        let left = |cell: &Cell<usize>, used| cell.set(cell.get().saturating_sub(used));
        left(&self.pieces_left, 1);
        left(&self.bytes_left, bytes);
    }

    fn is_used_up(&self) -> bool {
        self.pieces_left.get() == 0 || self.bytes_left.get() == 0
    }

    /// The facts that the command line keeps in the database itself: JSON, usually written as
    /// hexadecimal numbers.
    fn facts(&self) -> rusqlite::Result<Value> {
        if self.is_app || !self.database.columns("meta")?.have(&["key", "value"]) {
            return Ok(Value::Null);
        }
        let query = format!(
            "SELECT {} FROM meta WHERE key = '0'",
            database::limited("value")
        );
        let facts = self.database.one(&query, [], |row| {
            let facts = row.get_ref(0)?.as_bytes_or_null()?.unwrap_or_default();
            Ok(match bytes_of(facts) {
                Some(facts) => lines::parse(&facts),
                None => lines::parse(facts),
            })
        })?;
        Ok(facts.flatten().unwrap_or(Value::Null))
    }

    /// Hands over all messages for the AI model, in the order in which they were stored. Only the
    /// command line keeps them where they can be told apart from everything else.
    fn messages(&self, mut take: impl FnMut(&[u8])) -> rusqlite::Result<()> {
        if self.is_app {
            return Ok(());
        }
        let query = format!(
            "SELECT {} FROM blobs WHERE hex(substr(data, 1, 1)) = '7B' ORDER BY rowid",
            database::limited("data")
        );
        self.database.each(&query, [], |row| {
            let message = row.get_ref(0)?.as_bytes_or_null()?.unwrap_or_default();
            if !self.is_used_up() {
                self.use_up(message.len());
                take(message);
            }
            Ok(())
        })
    }
}

/// From hexadecimal numbers, two digits for each byte.
fn bytes_of(digits: &[u8]) -> Option<Vec<u8>> {
    let pairs = digits.chunks(2).map(|pair| {
        let pair = std::str::from_utf8(pair).ok();
        let pair = pair.filter(|pair| pair.len() == 2)?;
        u8::from_str_radix(pair, 16).ok()
    });
    pairs.collect()
}

/// The time in a field, in milliseconds.
fn time_in(message: &Message, field: u64) -> Option<String> {
    time::from_number(message.number(field) as f64)
}

/// Newer roots begin with a few facts as JSON, and the length of this JSON before it.
fn split_root(root: &[u8]) -> (Value, &[u8]) {
    let parts = root.split_first_chunk().and_then(|(length, rest)| {
        let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
        let (facts, state) = rest.split_at_checked(length)?;
        Some((lines::parse(facts).filter(Value::is_object)?, state))
    });
    parts.unwrap_or((Value::Null, root))
}

struct Reading<'a> {
    chat: Builder,
    store: &'a Store<'a>,
    /// Whether at least one turn was found.
    has_turns: bool,
}

impl Reading<'_> {
    fn facts(&mut self, facts: &Value) {
        let title = text_at(facts, "/title").or(text_at(facts, "/name"));
        // This is what a chat is called before it has a title.
        if let Some(title) = title.filter(|title| !matches!(*title, "New Agent" | "New Chat")) {
            self.chat.title(title);
        }
        if let Some(folder) = text_at(facts, "/workspacePaths/0") {
            self.chat.folder(&files::folder_of(folder));
        }
        let time = |name| facts.get(name).and_then(time::from_value);
        let started = time("createdAtMs").or(time("createdAt"));
        self.chat.times(started, time("updatedAtMs"));
    }

    /// Reads the whole chat. Returns whether anything was familiar.
    fn root(&mut self, root: Option<&[u8]>) -> rusqlite::Result<bool> {
        let (facts, state) = split_root(root.unwrap_or_default());
        let state = Message::new(state);
        for folder in state.all(9) {
            let folder = String::from_utf8_lossy(folder);
            self.chat.folder(&files::folder_of(&folder));
        }
        let row = |place| facts.pointer(place).and_then(Value::as_u64);
        if let (Some(first), Some(end)) = (row("/turns/0"), row("/turns/1")) {
            // The names of the turns are in rows of their own, except for the last one.
            for row in first..end {
                if self.store.is_used_up() {
                    break;
                }
                let row = self.store.value(&format!("agentHost:turns:{row:012}"))?;
                self.turn(row.as_deref().and_then(|row| row.get(..NAME)))?;
            }
            if let Some(last) = text_at(&facts, "/lastTurn") {
                self.turn(bytes_of(last.as_bytes()).as_deref())?;
            }
        } else {
            for name in state.all(8) {
                self.turn(Some(name))?;
            }
        }
        if self.has_turns {
            return Ok(true);
        }
        // The first versions had no turns, only the messages for the AI model. If there are notes
        // about turns that were not found, they only count if there are no such messages, either.
        let is_incomplete = self.chat.len() > 0;
        self.chat.undo_from(0);
        let names: Vec<&[u8]> = state.all(1).filter(|name| name.len() == NAME).collect();
        for name in &names {
            if let Some(message) = self.store.piece(name)? {
                self.message(&message);
            }
        }
        let is_familiar = facts.is_object()
            || root.is_some_and(<[u8]>::is_empty)
            || !names.is_empty()
            || state.all(8).any(|name| name.len() == NAME);
        if is_familiar {
            if is_incomplete && self.chat.len() == 0 {
                self.chat.note(INCOMPLETE);
            }
            return Ok(true);
        }
        let store = self.store;
        store.messages(|message| self.message(message))?;
        Ok(self.chat.len() > 0)
    }

    /// A piece that has to be there.
    fn needed(&mut self, name: Option<&[u8]>) -> rusqlite::Result<Option<Vec<u8>>> {
        let piece = self.store.piece(name.unwrap_or_default())?;
        if piece.is_none() && !self.store.is_used_up() {
            self.chat.note(INCOMPLETE);
        }
        Ok(piece)
    }

    fn turn(&mut self, name: Option<&[u8]>) -> rusqlite::Result<()> {
        let Some(turn) = self.needed(name)? else {
            return Ok(());
        };
        self.has_turns = true;
        let turn = Message::new(&turn);
        let (agent, shell) = (turn.message(1), turn.message(2));
        if let Some(name) = agent.bytes(1)
            && let Some(message) = self.needed(Some(name))?
        {
            let started = time_in(&agent.message(17), 3);
            self.typed(&Message::new(&message), started)?;
        }
        for name in agent.all(2) {
            if let Some(step) = self.store.piece(name)? {
                self.step(&Message::new(&step))?;
            }
        }
        // A command that the person ran.
        if let Some(name) = shell.bytes(1)
            && let Some(command) = self.needed(Some(name))?
        {
            let output = self.store.piece(shell.bytes(2).unwrap_or_default())?;
            let output = output.unwrap_or_default();
            let output = Message::new(&output);
            let texts = [output.text(1), output.text(2)];
            let used = Use {
                name: "shell".to_string(),
                input: json!({ "command": Message::new(&command).text(1) }),
                output: Some((texts.join("\n"), output.number(3) != 0)),
            };
            self.used(used, None, None);
        }
        Ok(())
    }

    fn typed(&mut self, message: &Message, started: Option<String>) -> rusqlite::Result<()> {
        // The program pushes the assistant on with such messages.
        if message.number(5) != 0 {
            return Ok(());
        }
        let mut text = message.text(1);
        if text.is_empty()
            && let Some(name) = message.bytes(18)
        {
            // A long text is a piece of its own.
            let piece = self.needed(Some(name))?.unwrap_or_default();
            text = String::from_utf8_lossy(&piece).into_owned();
        }
        let at = time_in(message, 25).or(started);
        let has_picture = message.message(3).bytes(1).is_some();
        match has_picture && text.trim().is_empty() {
            true => self.chat.user("[picture]", at),
            false => self.chat.user(&text, at),
        }
        Ok(())
    }

    /// An answer or the use of a tool. The third kind of step is hidden reasoning.
    fn step(&mut self, step: &Message) -> rusqlite::Result<()> {
        if let Some(answer) = step.bytes(1) {
            let answer = Message::new(answer);
            self.chat.assistant(&answer.text(1), time_in(&answer, 2));
        } else if let Some(call) = step.bytes(2) {
            let call = Message::new(call);
            // If it is long, the whole step is a piece of its own.
            let name = call.message(34).bytes(1).unwrap_or_default();
            let whole = self.store.piece(name)?.unwrap_or_default();
            let whole = Message::new(&whole).message(2);
            let call = match whole.fields() {
                [] => call,
                _ => whole,
            };
            let used = Use::of(&call, self.store)?;
            self.used(used, time_in(&call, 59), time_in(&call, 60));
        }
        Ok(())
    }

    fn used(&mut self, used: Use, started: Option<String>, ended: Option<String>) {
        // The output is already known, so any id will do that is not used twice.
        let id = self.chat.len().to_string();
        self.chat.tool(Some(&id), &used.name, &used.input, started);
        if let Some((output, failed)) = used.output {
            let output = Value::String(output);
            self.chat
                .tool_output(Some(&id), None, &output, failed, ended);
        }
    }

    /// A message in the form in which the AI model gets it.
    fn message(&mut self, message: &[u8]) {
        let message = lines::parse(message).unwrap_or(Value::Null);
        // The program puts a summary in the place of older messages.
        if is_set(&message, "/providerOptions/cursor/isSummary") {
            return;
        }
        let failed = "/providerOptions/cursor/highLevelToolCallResult/isError";
        let failed = is_set(&message, failed);
        if let (Some(role), Some(content)) = (text_at(&message, "/role"), message.get("content")) {
            transcripts::add(&mut self.chat, role, content, failed);
        }
    }
}
