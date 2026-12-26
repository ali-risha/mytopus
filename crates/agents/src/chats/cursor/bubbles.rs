//! The large database of Cursor, `User/globalStorage/state.vscdb`, with the chats of all projects.
//!
//! Its table `cursorDiskKV` holds one JSON object per chat (`composerData:<chat>`), and since
//! 2025 one per message (`bubbleId:<chat>:<message>`). Before that, the messages were inside the
//! object of the chat. The database can have many gigabytes.

use std::collections::HashMap;
use std::path::Path;

use mytopus_core::chat::Chat;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value};

use super::{AGENT, Found};
use crate::chats::builder::Builder;
use crate::chats::database::{self, Database};
use crate::chats::lines::{self, Seen};
use crate::chats::text::{is_set, text_at};
use crate::chats::{files, time};
use crate::{AgentError, ChatRef};

pub const DATABASE: &str = "state.vscdb";

const TABLE: &str = "cursorDiskKV";
/// Most messages of one chat that are looked at.
const MOST_MESSAGES: usize = 500_000;

pub fn list(base: &Path) -> Result<Found, AgentError> {
    let Some(folder) = files::below(base, &["User", "globalStorage"])? else {
        return Ok(Found::default());
    };
    let path = folder.join(DATABASE);
    if files::changed(&path).is_none() {
        return Ok(Found::default());
    }
    let found = database::read(base, &path, |database| list_in(database, &path))?;
    found.ok_or_else(|| files::unknown(&path, "none of its tables is known"))
}

/// The few facts about a chat that the list needs. All others are skipped, which is much faster.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Facts {
    conversation: Option<Vec<IgnoredAny>>,
    subagent_info: Option<IgnoredAny>,
    subagent_composer_ids: Option<Vec<String>>,
}

fn list_in(database: &Database, path: &Path) -> rusqlite::Result<Option<Found>> {
    if !database.is_store(TABLE, "key", "value")? {
        // The first versions had no such table.
        let is_known = database.columns("ItemTable")?.have(&["key"]) || database.is_empty()?;
        return Ok(is_known.then(Found::default));
    }
    let entries = entries(database)?;
    let messages = messages(database)?;
    let mut found = Found::default();
    let query = format!(
        "SELECT {}, rowid, octet_length(value) FROM {TABLE}
         WHERE key >= 'composerData:' AND key < 'composerData;' ORDER BY key LIMIT {}",
        database::id("substr(key, 14)"),
        database::MOST_CHATS
    );
    let facts_query = format!(
        "SELECT {} FROM {TABLE} WHERE rowid = ?1",
        database::limited("value")
    );
    database.each(&query, [], |row| {
        let session = database::text(row, 0).unwrap_or_default();
        let entry = entries.get(&session);
        let count = messages.get(&session);
        let mut is_subagent = entry.and_then(|entry| entry.is_subagent);
        let mut is_used = count.is_some();
        if is_subagent.is_none() || !is_used {
            let facts = database.one(&facts_query, [row.get::<_, i64>(1)?], |row| {
                let data = row.get_ref(0)?.as_bytes_or_null()?.unwrap_or_default();
                Ok(serde_json::from_slice::<Facts>(data))
            })?;
            let facts = facts.and_then(Result::ok).unwrap_or_default();
            is_subagent = is_subagent.or(Some(facts.subagent_info.is_some()));
            is_used |= facts.conversation.is_some_and(|list| !list.is_empty());
            let subagents = facts.subagent_composer_ids.into_iter().flatten();
            let room = database::MOST_CHATS.saturating_sub(found.subagents.len());
            found.subagents.extend(subagents.take(room));
        }
        if is_subagent == Some(true) {
            found.subagents.push(session);
        } else if is_used && files::is_session(&session) {
            let entry = entry.map_or("", |entry| entry.stamp.as_str());
            let stamp = format!("{} {count:?} {entry}", database::stamp(row));
            found.chats.push(ChatRef {
                session,
                path: path.to_path_buf(),
                stamp: files::fingerprint(stamp.as_bytes()),
            });
        }
        Ok(())
    })?;
    Ok(Some(found))
}

/// What the app's own list says about a chat.
struct Entry {
    stamp: String,
    is_subagent: Option<bool>,
}

/// The app's own list of chats. It became a table of its own in 2026, and was one JSON object
/// before.
fn entries(database: &Database) -> rusqlite::Result<HashMap<String, Entry>> {
    let mut entries = HashMap::new();
    let columns = database.columns("composerHeaders")?;
    if columns.have(&["composerId"]) {
        let query = format!(
            "SELECT {}, {}, {}, {} FROM composerHeaders LIMIT {}",
            columns.id("composerId"),
            columns.get("isSubagent"),
            columns.get("lastUpdatedAt"),
            columns.get("value"),
            database::MOST_CHATS
        );
        database.each(&query, [], |row| {
            let entry = Entry {
                stamp: database::stamp(row),
                is_subagent: database::number(row, 1).map(|is| is != 0.0),
            };
            entries.insert(database::text(row, 0).unwrap_or_default(), entry);
            Ok(())
        })?;
        return Ok(entries);
    }
    let list = old_entries(database)?;
    let list = list.pointer("/allComposers").and_then(Value::as_array);
    for entry in list.into_iter().flatten() {
        if let Some(id) = text_at(entry, "/composerId") {
            let entry = Entry {
                stamp: files::fingerprint(entry.to_string().as_bytes()),
                is_subagent: None,
            };
            entries.insert(id.to_string(), entry);
        }
    }
    Ok(entries)
}

fn old_entries(database: &Database) -> rusqlite::Result<Value> {
    if !database.columns("ItemTable")?.have(&["key", "value"]) {
        return Ok(Value::Null);
    }
    let query = format!(
        "SELECT {} FROM ItemTable WHERE key = 'composer.composerHeaders'",
        database::limited("value")
    );
    let list = database.one(&query, [], |row| Ok(database::json(row, 0)))?;
    Ok(list.flatten().unwrap_or(Value::Null))
}

/// How many messages each chat has, and the number of the newest one. For that, SQLite only
/// reads the index of the table, not the messages.
fn messages(database: &Database) -> rusqlite::Result<HashMap<String, (usize, i64)>> {
    let mut found = HashMap::new();
    let mut session = String::new();
    let mut count = (0, 0);
    let query = format!(
        "SELECT {}, rowid FROM {TABLE}
         WHERE key >= 'bubbleId:' AND key < 'bubbleId;' ORDER BY key",
        database::id("key")
    );
    database.each(&query, [], |row| {
        let key = row.get_ref(0)?.as_bytes_or_null()?.unwrap_or_default();
        let key = std::str::from_utf8(key).unwrap_or_default();
        let own = key.split(':').nth(1).unwrap_or_default();
        if own != session {
            let before = std::mem::replace(&mut session, own.to_string());
            let count = std::mem::take(&mut count);
            if found.len() < database::MOST_CHATS {
                found.insert(before, count);
            }
        }
        count = (count.0 + 1, row.get::<_, i64>(1)?.max(count.1));
        Ok(())
    })?;
    found.insert(session, count);
    Ok(found)
}

pub fn read(base: &Path, chat: &ChatRef) -> Result<Chat, AgentError> {
    let found = database::read(base, &chat.path, |database| {
        if !database.is_store(TABLE, "key", "value")? {
            return Ok(None);
        }
        let store = Store {
            database,
            session: &chat.session,
        };
        let Some(data) = store.value(&format!("composerData:{}", chat.session))? else {
            return Ok(None);
        };
        let mut reading = Reading {
            chat: Builder::new(AGENT, &chat.session),
            tools: old_tools(&data),
        };
        reading.facts(&data);
        // The app's own list can know more than an older chat itself.
        reading.facts(&store.entry()?);
        let inline = data.get("conversation").and_then(Value::as_array);
        for message in inline.into_iter().flatten() {
            reading.message(message);
        }
        for id in store.order(&data)? {
            let key = format!("bubbleId:{}:{id}", chat.session);
            if let Some(message) = store.value(&key)? {
                reading.message(&message);
            }
        }
        Ok(Some(reading.chat.finish()))
    })?;
    // The person deleted the chat since it was listed.
    found.ok_or_else(|| AgentError::Changed(chat.path.clone()))
}

/// The database, for one chat.
struct Store<'a> {
    database: &'a Database,
    session: &'a str,
}

impl Store<'_> {
    /// The JSON value of a key. Something else counts as an empty value.
    fn value(&self, key: &str) -> rusqlite::Result<Option<Value>> {
        let query = format!(
            "SELECT {} FROM {TABLE} WHERE key = ?1",
            database::limited("value")
        );
        self.database.one(&query, [key], |row| {
            Ok(database::json(row, 0).unwrap_or(Value::Null))
        })
    }

    /// The chat in the app's own list.
    fn entry(&self) -> rusqlite::Result<Value> {
        let columns = self.database.columns("composerHeaders")?;
        if columns.have(&["composerId", "value"]) {
            let query = format!(
                "SELECT {} FROM composerHeaders WHERE composerId = ?1",
                columns.get("value")
            );
            let entry = self
                .database
                .one(&query, [self.session], |row| Ok(database::json(row, 0)))?;
            return Ok(entry.flatten().unwrap_or(Value::Null));
        }
        let mut list = old_entries(self.database)?;
        let list = list.pointer_mut("/allComposers");
        let entry = list.and_then(Value::as_array_mut).and_then(|list| {
            list.iter_mut()
                .find(|entry| text_at(entry, "/composerId") == Some(self.session))
        });
        Ok(entry.map_or(Value::Null, Value::take))
    }

    /// The ids of the messages in the right order. Messages that the person took back are no
    /// longer among them, although the app does not delete them.
    fn order(&self, data: &Value) -> rusqlite::Result<Vec<String>> {
        let mut order = Vec::new();
        let mut seen = Seen::default();
        let mut take = |list: &Value| {
            for entry in list.as_array().into_iter().flatten() {
                let is_shown = entry.pointer("/grouping/isRenderable") != Some(&Value::Bool(false));
                if let Some(id) = text_at(entry, "/bubbleId")
                    && is_shown
                    && order.len() < MOST_MESSAGES
                    && seen.add(id, 0)
                {
                    order.push(id.to_string());
                }
            }
        };
        if let Some(list) = data.get("fullConversationHeadersOnly") {
            take(list);
        }
        // Newer versions keep the list of a long chat in several parts.
        let query = format!(
            "SELECT {} FROM {TABLE} WHERE key >= ?1 AND key < ?2 ORDER BY key LIMIT 10000",
            database::limited("value")
        );
        self.database
            .each(&query, self.keys("composerConvHeaders"), |row| {
                match database::json(row, 0) {
                    Some(Value::Object(fields)) => fields.values().for_each(&mut take),
                    list => take(&list.unwrap_or(Value::Null)),
                }
                Ok(())
            })?;
        let has_inline = data.pointer("/conversation/0").is_some();
        if order.is_empty() && !has_inline {
            // Without a list, they are in the order in which they were stored.
            let query = format!(
                "SELECT {} FROM {TABLE} WHERE key >= ?1 AND key < ?2
                 ORDER BY rowid LIMIT {MOST_MESSAGES}",
                database::id("substr(key, length(?1) + 1)")
            );
            self.database.each(&query, self.keys("bubbleId"), |row| {
                order.extend(database::text(row, 0));
                Ok(())
            })?;
        }
        Ok(order)
    }

    /// From the first possible key of this kind for this chat to the first one after them.
    fn keys(&self, kind: &str) -> [String; 2] {
        [":", ";"].map(|end| format!("{kind}:{}{end}", self.session))
    }
}

struct Reading {
    chat: Builder,
    /// Uses of tools in the oldest format, by the id of the message.
    tools: Map<String, Value>,
}

impl Reading {
    fn facts(&mut self, data: &Value) {
        self.chat.title(text_at(data, "/name").unwrap_or_default());
        let places = [
            "/workspaceIdentifier/uri/fsPath",
            "/agentLocation/environment/uri/fsPath",
            "/trackedGitRepos/0/repoPath",
        ];
        for folder in places.iter().filter_map(|place| text_at(data, place)) {
            self.chat.folder(folder);
        }
        let time = |name| data.get(name).and_then(time::from_value);
        self.chat.times(time("createdAt"), time("lastUpdatedAt"));
    }

    fn message(&mut self, message: &Value) {
        let at = ["/createdAt", "/timingInfo/clientStartTime"]
            .iter()
            .find_map(|place| time::from_value(message.pointer(place)?));
        let text = text_at(message, "/text").unwrap_or_default();
        match message.get("type").and_then(Value::as_u64) {
            Some(1) => self.typed(message, text, at),
            Some(2) => {
                self.chat.assistant(text, at.clone());
                let old = text_at(message, "/bubbleId").and_then(|id| self.tools.remove(id));
                if let Some(tool) = message.get("toolFormerData").or(old.as_ref()) {
                    self.tool(tool, at);
                }
            }
            _ => {}
        }
    }

    fn typed(&mut self, message: &Value, text: &str, at: Option<String>) {
        // The program pushes the assistant on with such messages, and does not show them.
        if is_set(message, "/isNudge") || is_set(message, "/skipRendering") {
            return;
        }
        if let Some(address) = text_at(message, "/workspaceUris/0") {
            self.chat.folder(&files::folder_of(address));
        }
        let has_picture = message.pointer("/images/0").is_some();
        match has_picture && text.trim().is_empty() {
            true => self.chat.user("[picture]", at),
            false => self.chat.user(text, at),
        }
    }

    fn tool(&mut self, tool: &Value, at: Option<String>) {
        // Some messages have such a field, although no tool was used.
        let Some(name) = text_at(tool, "/name").filter(|name| !name.is_empty()) else {
            return;
        };
        let get = |name| {
            let value: Option<&Value> = tool.get(name);
            value.filter(|value| !value.is_null() && value.as_str() != Some(""))
        };
        // The output is in the same place, so any id will do that is not used twice.
        let id = self.chat.len().to_string();
        let input = get("params").or(get("rawArgs")).unwrap_or(&Value::Null);
        self.chat.tool(Some(&id), name, input, at.clone());
        let (output, failed) = match text_at(tool, "/status") {
            Some("completed") => (get("result").cloned(), false),
            Some("error") => (get("error").map(message_of), true),
            Some("cancelled") => (Some(Value::from("cancelled")), true),
            // Still running.
            _ => return,
        };
        let output = output.unwrap_or(Value::Null);
        self.chat.tool_output(Some(&id), None, &output, failed, at);
    }
}

/// The readable part of an error, which is an object or JSON inside a text.
fn message_of(error: &Value) -> Value {
    let inner = error
        .as_str()
        .and_then(|text| lines::parse(text.as_bytes()));
    let error = inner.as_ref().unwrap_or(error);
    let names = ["/clientVisibleErrorMessage", "/modelVisibleErrorMessage"];
    let message = names.iter().find_map(|name| text_at(error, name));
    message.map_or_else(|| error.clone(), Value::from)
}

/// In the oldest format, the uses of tools were not in the messages, but beside them.
fn old_tools(data: &Value) -> Map<String, Value> {
    let capabilities = data.get("capabilities").and_then(Value::as_array);
    // This number stands for tools.
    let is_tools = |own: &&Value| own.get("type").and_then(Value::as_u64) == Some(15);
    let tools = capabilities.and_then(|list| list.iter().find(is_tools));
    let tools = tools.and_then(|tools| match tools.pointer("/data/bubbleDataMap")? {
        Value::String(text) => lines::parse(text.as_bytes()),
        map => Some(map.clone()),
    });
    match tools {
        Some(Value::Object(tools)) => tools,
        _ => Map::new(),
    }
}
