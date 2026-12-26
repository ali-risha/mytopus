//! Chats of Hermes: the database `state.db` in its folder, and one more in each profile.
//!
//! What is known about it comes from the documentation and the source code of Hermes itself,
//! `NousResearch/hermes-agent`. Its tables get new columns often, so nearly every column may be
//! missing.

mod added;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use mytopus_core::chat::{Chat, Role};
use rusqlite::Row;
use serde_json::Value;

use self::added::Typed;
use super::builder::Builder;
use super::database::{self, Columns, Database};
use super::files;
use super::lines::{self, Seen};
use super::text::{self, is_set, text_at};
use crate::{AgentError, ChatReader, ChatRef, Machine, Os};

pub struct Hermes;

const AGENT: &str = "hermes";
const DATABASE: &str = "state.db";

/// Sources of sessions that the person did not start by writing something: other agents, planned
/// jobs, and events of other programs. Hermes leaves most of them out of its own lists, too.
const NOT_OWN: &[&str] = &[
    "subagent",
    "tool",
    "kanban",
    "oneshot",
    "cron",
    "webhook",
    "push",
    "batch",
    "homeassistant",
];

/// Kinds of messages that look like the person's, but were written by the program.
const NOT_TYPED: &[&str] = &[
    "internal_notification",
    "process_complete",
    "async_delegation_complete",
    "hidden",
    "model_switch",
    "failed_turn",
];

/// Most sessions that one chat can consist of, and most messages in one session.
const MOST_PARTS: usize = 10_000;
const MOST_MESSAGES: usize = 2_000_000;
/// How many seconds the next session of a chat may begin before the last one is marked as ended.
const TOLERANCE: f64 = 5.0;

impl ChatReader for Hermes {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        files::gather(roots(machine).iter().map(|root| {
            let paths = databases(root)?;
            files::gather(paths.iter().map(|path| list_in(root, path)))
        }))
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let roots = roots(machine);
        let root = roots
            .iter()
            .find(|root| chat.path.starts_with(root))
            .ok_or_else(|| files::unknown(&chat.path, "it is not in the agent's folder"))?;
        let found = database::read(root, &chat.path, |database| {
            let Some(sessions) = Sessions::load(database)? else {
                return Ok(None);
            };
            let mut reading = Reading {
                chat: Builder::new(AGENT, &chat.session),
                seen: Seen::default(),
                is_copy: false,
            };
            let parts = sessions.parts(&chat.session);
            for (number, part) in parts.iter().enumerate() {
                reading.is_copy = number > 0;
                reading.session(database, &part.id)?;
            }
            Ok((!parts.is_empty()).then(|| reading.chat.finish()))
        })?;
        // The person deleted the chat since it was listed.
        found.ok_or_else(|| AgentError::Changed(chat.path.clone()))
    }
}

/// The folders in which Hermes keeps its files. On Windows, older versions used another one.
fn roots(machine: &Machine) -> Vec<PathBuf> {
    let usual = machine.home.join(".hermes");
    match machine.var("HERMES_HOME") {
        Some(_) => vec![machine.dir("HERMES_HOME", ".hermes")],
        None if machine.os == Os::Windows => vec![machine.app_data().join("hermes"), usual],
        None => vec![usual],
    }
}

/// The databases in such a folder.
fn databases(root: &Path) -> Result<Vec<PathBuf>, AgentError> {
    let Some(root) = files::below(root, &[])? else {
        return Ok(Vec::new());
    };
    let profiles = files::folders(files::entries(&root.join("profiles")));
    let mut paths = vec![root.join(DATABASE)];
    paths.extend(profiles.map(|profile| profile.path.join(DATABASE)));
    paths.retain(|path| files::changed(path).is_some());
    Ok(paths)
}

fn list_in(root: &Path, path: &Path) -> Result<Vec<ChatRef>, AgentError> {
    let found = database::read(root, path, |database| {
        let Some(sessions) = Sessions::load(database)? else {
            return Ok(database.is_empty()?.then(Vec::new));
        };
        // Newer versions count every change of a chat. In older ones, a message that was taken
        // back can only be noticed by looking at all of them.
        let is_counted = database.columns("sessions")?.have(&["transcript_revision"]);
        let more: &[_] = match is_counted {
            true => &[],
            false => &[("total", "active")],
        };
        let messages = database.counts("messages", "session_id", more)?;
        let chats = sessions.own().filter_map(|session| {
            let mut stamp = String::new();
            let mut is_used = false;
            for part in sessions.parts(&session.id) {
                let messages = messages.get(&part.id);
                is_used |= messages.is_some();
                stamp.push_str(&part.stamp);
                stamp.push_str(messages.map_or("", String::as_str));
            }
            (is_used && files::is_session(&session.id)).then(|| ChatRef {
                session: session.id.clone(),
                path: path.to_path_buf(),
                stamp: files::fingerprint(stamp.as_bytes()),
            })
        });
        Ok(Some(chats.collect()))
    })?;
    found.ok_or_else(|| files::unknown(path, "none of its tables is known"))
}

struct Session {
    id: String,
    parent: Option<String>,
    source: String,
    end_reason: String,
    started: Option<f64>,
    ended: Option<f64>,
    /// The person went back to an earlier point, or started again.
    is_new_chat: bool,
    is_delegated: bool,
    /// Not shown in the lists of Hermes.
    is_hidden: bool,
    stamp: String,
}

/// All sessions in a database.
///
/// When a chat becomes too long for the model, some versions of Hermes end the session and go on
/// in a new one that starts with a summary. For the person that is still the same chat, so such
/// sessions are put together again, under the id of the first one.
struct Sessions {
    all: Vec<Session>,
    places: HashMap<String, usize>,
    /// Which session goes on with another one.
    next: HashMap<usize, usize>,
}

impl Sessions {
    /// Returns nothing if there are no tables that are known.
    fn load(database: &Database) -> rusqlite::Result<Option<Self>> {
        let columns = database.columns("sessions")?;
        let messages = database.columns("messages")?;
        if !columns.have(&["id"]) || !messages.have(&["id", "session_id", "role", "content"]) {
            return Ok(None);
        }
        let kept = ["id", "parent_session_id", "source", "end_reason"];
        let others = [
            "started_at",
            "ended_at",
            "model_config",
            "hidden",
            // Only for the stamp.
            "title",
            "last_activity_at",
            "transcript_revision",
        ];
        let query = format!(
            "SELECT {}, {} FROM sessions ORDER BY {}, id LIMIT {}",
            kept.map(|name| columns.id(name)).join(", "),
            others.map(|name| columns.get(name)).join(", "),
            columns.get("started_at"),
            database::MOST_CHATS
        );
        let mut sessions = Self {
            all: Vec::new(),
            places: HashMap::new(),
            next: HashMap::new(),
        };
        database.each(&query, [], |row| {
            let config = database::json(row, 6).unwrap_or(Value::Null);
            let has = |mark| config.get(mark).is_some_and(|value| !value.is_null());
            let session = Session {
                id: database::text(row, 0).unwrap_or_default(),
                parent: database::text(row, 1).filter(|parent| !parent.is_empty()),
                source: database::text(row, 2).unwrap_or_default(),
                end_reason: database::text(row, 3).unwrap_or_default(),
                started: database::number(row, 4),
                ended: database::number(row, 5),
                is_new_chat: has("_branched_from") || has("_reset_from"),
                is_delegated: has("_delegate_from"),
                is_hidden: database::number(row, 7).is_some_and(|hidden| hidden != 0.0),
                stamp: database::stamp(row),
            };
            sessions
                .places
                .insert(session.id.clone(), sessions.all.len());
            sessions.all.push(session);
            Ok(())
        })?;
        for (place, session) in sessions.all.iter().enumerate() {
            if let Some((parent, _)) = sessions.goes_on_with(session) {
                // If there are several, the one that started last counts.
                sessions.next.insert(parent, place);
            }
        }
        Ok(Some(sessions))
    }

    fn parent(&self, session: &Session) -> Option<(usize, &Session)> {
        let place = *self.places.get(session.parent.as_ref()?)?;
        Some((place, self.all.get(place)?))
    }

    /// The session that this one goes on with, if it does.
    fn goes_on_with(&self, session: &Session) -> Option<(usize, &Session)> {
        self.parent(session).filter(|(_, parent)| {
            parent.end_reason == "compression"
                && !session.is_new_chat
                && !session.is_delegated
                && !matches!(session.source.as_str(), "tool" | "subagent")
                && started_after(session, parent)
        })
    }

    /// The first sessions of all chats that the person had. A session with a parent belongs to a
    /// subagent, unless there is a sign that it does not.
    fn own(&self) -> impl Iterator<Item = &Session> {
        self.all.iter().filter(|session| {
            let is_branch = || {
                self.parent(session).is_some_and(|(_, parent)| {
                    parent.end_reason == "branched" && started_after(session, parent)
                })
            };
            !(session.is_delegated || session.is_hidden)
                && !NOT_OWN.contains(&session.source.as_str())
                && (session.parent.is_none() || session.is_new_chat || is_branch())
        })
    }

    /// All sessions of a chat, the first one first.
    fn parts(&self, first: &str) -> Vec<&Session> {
        let mut parts = Vec::new();
        // In a damaged database, sessions could go on in a circle.
        let mut seen = HashSet::new();
        let mut place = self.places.get(first).copied();
        while let Some(number) = place.filter(|number| seen.insert(*number))
            && let Some(session) = self.all.get(number)
            && parts.len() < MOST_PARTS
        {
            parts.push(session);
            place = self.next.get(&number).copied();
        }
        parts
    }
}

fn started_after(session: &Session, parent: &Session) -> bool {
    match (session.started, parent.ended) {
        (Some(started), Some(ended)) => started + TOLERANCE >= ended,
        _ => true,
    }
}

/// The columns of a message, in the order of the query.
const COLUMNS: [&str; 9] = [
    "role",
    "content",
    "timestamp",
    "tool_call_id",
    "tool_calls",
    "tool_name",
    "message_uid",
    "display_kind",
    "display_metadata",
];

struct Reading {
    chat: Builder,
    /// What was already read. After it replaced a part by a summary, Hermes stores the messages
    /// that it kept a second time.
    seen: Seen,
    /// Whether only such copies have come so far in this session.
    is_copy: bool,
}

impl Reading {
    fn session(&mut self, database: &Database, id: &str) -> rusqlite::Result<()> {
        let columns = database.columns("sessions")?;
        let facts = ["title", "cwd", "started_at", "ended_at"].map(|name| columns.get(name));
        let query = format!("SELECT {} FROM sessions WHERE id = ?1", facts.join(", "));
        database.one(&query, [id], |row| {
            self.chat.title(&database::text(row, 0).unwrap_or_default());
            self.chat
                .folder(&database::text(row, 1).unwrap_or_default());
            let started = database::time_of(row, 2).filter(|_| !self.is_copy);
            self.chat.times(started, database::time_of(row, 3));
            Ok(())
        })?;

        // First only the numbers, because sorting whole messages could need a lot of memory.
        let columns = database.columns("messages")?;
        let query = format!(
            "SELECT id FROM messages WHERE session_id = ?1 AND {} ORDER BY id LIMIT {MOST_MESSAGES}",
            visible(&columns)
        );
        let mut numbers: Vec<i64> = Vec::new();
        database.each(&query, [id], |row| {
            numbers.push(row.get(0)?);
            Ok(())
        })?;
        let query = format!(
            "SELECT {} FROM messages WHERE id = ?1",
            COLUMNS.map(|name| columns.get(name)).join(", ")
        );
        for number in numbers {
            database.one(&query, [number], |row| {
                self.message(row);
                Ok(())
            })?;
        }
        Ok(())
    }

    fn message(&mut self, row: &Row<'_>) {
        let text = |column| database::text(row, column);
        let content = content(text(1).unwrap_or_default());
        let at = database::time_of(row, 2);
        match text(0).as_deref() {
            Some("user") if is_typed(row) => self.typed(row, &content, at),
            Some("assistant") => self.answer(row, &content, at),
            // Older versions put what the person writes in the meantime into such an output. It
            // stays there, because a web page could contain the same marks.
            Some("tool") => {
                let (id, name) = (text(3), text(5));
                self.chat
                    .tool_output(id.as_deref(), name.as_deref(), &content, false, at);
            }
            // Instructions for the model, and notes about the session.
            _ => {}
        }
    }

    fn typed(&mut self, row: &Row<'_>, content: &Value, at: Option<String>) {
        let words = match added::typed(&text::blocks(content).join("\n")) {
            Typed::Words(words) => words,
            Typed::Uncertain => {
                let note = "Mytopus left out a message here. The agent loaded a skill with it, and \
                            it is not certain which words are from the person.";
                self.chat.note(note);
                return;
            }
        };
        let words = match text::attachment(content) {
            Some(attachment) if words.is_empty() => attachment.to_string(),
            _ => words,
        };
        if !words.is_empty() && self.is_new(Role::User, row, &words) {
            self.chat.user(&words, at);
        }
    }

    fn answer(&mut self, row: &Row<'_>, content: &Value, at: Option<String>) {
        let words = added::answered(&text::blocks(content).join("\n"));
        let calls = database::json(row, 4);
        let calls = calls.as_ref().and_then(Value::as_array);
        let calls = calls.map(Vec::as_slice).unwrap_or_default();
        let ids: Vec<&str> = calls.iter().filter_map(id_of).collect();
        let is_empty = words.is_empty() && calls.is_empty();
        if is_empty || !self.is_new(Role::Assistant, row, &format!("{words}\n{ids:?}")) {
            return;
        }
        self.chat.assistant(&words, at.clone());
        for call in calls {
            let name = text_at(call, "/function/name").unwrap_or("tool");
            let input = call.pointer("/function/arguments").unwrap_or(&Value::Null);
            self.chat.tool(id_of(call), name, input, at.clone());
        }
    }

    /// Whether a message is not a copy of one that was already read.
    fn is_new(&mut self, role: Role, row: &Row<'_>, content: &str) -> bool {
        let same = format!("{role:?} {content}");
        let mark = match database::text(row, 6).filter(|id| !id.is_empty()) {
            Some(id) => format!("id {id}"),
            None => format!("at {:?} {same}", database::number(row, 2)),
        };
        let is_known = !self.seen.add(&same, 0);
        if !self.seen.add(&mark, 0) || (self.is_copy && is_known) {
            return false;
        }
        self.is_copy = false;
        true
    }
}

fn id_of(call: &Value) -> Option<&str> {
    text_at(call, "/id").or(text_at(call, "/call_id"))
}

/// SQL for the messages that belong to a chat. Those that the person took back are not active.
/// Neither are those that were replaced by a summary, but they still belong to it.
fn visible(columns: &Columns) -> String {
    let mut conditions = vec!["1"];
    if columns.have(&["active", "compacted"]) {
        conditions.push("(active = 1 OR compacted = 1)");
    } else if columns.have(&["active"]) {
        conditions.push("active = 1");
    }
    // Messages in a group that were not meant for the agent. Others may have written them.
    if columns.have(&["observed"]) {
        conditions.push("ifnull(observed, 0) = 0");
    }
    if columns.have(&["_compressed_summary"]) {
        conditions.push("ifnull(_compressed_summary, 0) = 0");
    }
    conditions.join(" AND ")
}

/// Whether the person wrote this. Newer versions say so if it was the program.
fn is_typed(row: &Row<'_>) -> bool {
    let kind = database::text(row, 7).unwrap_or_default();
    let more = database::json(row, 8).unwrap_or(Value::Null);
    !NOT_TYPED.contains(&kind.as_str())
        && !is_set(&more, "/model_only")
        && text_at(&more, "/presentation") != Some("notice")
}

/// The content of a message: a text, or a list of blocks, which Hermes marks in its own way.
fn content(text: String) -> Value {
    match text.strip_prefix("\0json:") {
        Some(blocks) => lines::parse(blocks.as_bytes()).unwrap_or(Value::Null),
        None => Value::String(text),
    }
}
