//! Chats of Antigravity: `<app>/brain/<chat>/.system_generated/logs/transcript.jsonl` below
//! `~/.gemini`, one step per line.
//!
//! Google documents that these files exist, but not what is in them. The steps are read the way
//! the open-source programs of SpecStory (`specstoryai/getspecstory`) and Entire (`entireio/cli`)
//! do it. Where the title, the folder and the parent of a chat are stored is less certain, so a
//! chat is also read without them.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use mytopus_core::chat::Chat;
use serde_json::{Map, Value};

use super::builder::Builder;
use super::lines::{self, Collector, Line, Lines, Seen};
use super::text::{self, text_at};
use super::{database, files, time};
use crate::{AgentError, ChatReader, ChatRef, Machine};

pub struct Antigravity;

const AGENT: &str = "antigravity";

/// The command line, the app, the editor in older versions, and the one inside other editors.
const APPS: &[&str] = &[
    "antigravity-cli",
    "antigravity",
    "antigravity-ide",
    "antigravity-acp",
];

/// The second one is shorter, but older versions have no other.
const TRANSCRIPTS: &[&str] = &["transcript_full.jsonl", "transcript.jsonl"];

/// Which steps are results, and of which tools. Results don't say to which use they belong.
const RESULTS: &[(&str, &[&str])] = &[
    ("RUN_COMMAND", &["run_command"]),
    ("VIEW_FILE", &["view_file"]),
    (
        "CODE_ACTION",
        &[
            "write_to_file",
            "replace_file_content",
            "multi_replace_file_content",
        ],
    ),
    ("GREP_SEARCH", &["grep_search"]),
    ("LIST_DIRECTORY", &["list_dir"]),
    ("SEARCH_WEB", &["search_web"]),
    ("READ_URL_CONTENT", &["read_url_content"]),
    ("GENERATE_IMAGE", &["generate_image"]),
    ("INVOKE_SUBAGENT", &["invoke_subagent"]),
    ("ASK_QUESTION", &["ask_question"]),
    ("MCP_TOOL", &[]),
    ("GENERIC", &[]),
];

/// Most uses of tools that can wait for their result at the same time.
const MOST_WAITING: usize = 200;
/// Most lines of the list of recent chats that are looked at for the folder of one.
const MOST_HISTORY: usize = 200_000;

impl ChatReader for Antigravity {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let base = machine.dir("GEMINI_HOME", ".gemini");
        // The same chat can be in the folders of several apps.
        let mut newest = BTreeMap::new();
        for app in APPS {
            let Some(app) = files::below(&base, &[app])? else {
                continue;
            };
            let titles = titles(&base, &app);
            for folder in files::folders(files::entries(&app.join("brain"))) {
                let Some(mut chat) = transcript(&folder) else {
                    continue;
                };
                if let Some(title) = titles.get(&chat.session) {
                    let title = files::fingerprint(title.as_bytes());
                    chat.stamp = format!("{}-{title}", chat.stamp);
                }
                let changed = files::changed(&chat.path);
                let place = newest.entry(chat.session.clone()).or_insert((None, None));
                if place.1.is_none() || place.0 < changed {
                    *place = (changed, Some(chat));
                }
            }
        }
        let chats = newest.into_values().filter_map(|(_, chat)| chat);
        Ok(chats.filter(|chat| is_own(&base, chat)).collect())
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let base = machine.dir("GEMINI_HOME", ".gemini");
        let mut reading = Reading {
            chat: Builder::new(AGENT, &chat.session),
            seen: Seen::default(),
            waiting: VecDeque::new(),
            uses: 0,
        };
        lines::read(&base, &chat.path, &mut reading)?;
        if let Some(app) = app_of(&chat.path) {
            if let Some(title) = titles(&base, app).get(&chat.session) {
                reading.chat.title(title);
            }
            let folder = folder_in_history(&base, app, &chat.session)
                .or_else(|| Origin::of(&base, app, &chat.session)?.folder);
            reading.chat.folder(&folder.unwrap_or_default());
        }
        Ok(reading.chat.finish())
    }
}

/// The best transcript in the folder of a chat.
fn transcript(folder: &files::Entry) -> Option<ChatRef> {
    let logs = files::below(&folder.path, &[".system_generated", "logs"]).ok()??;
    TRANSCRIPTS
        .iter()
        .find_map(|name| files::chat(&folder.name, &logs.join(name)))
}

/// The app's folder, from the path of a transcript.
fn app_of(transcript: &Path) -> Option<&Path> {
    transcript.ancestors().nth(5)
}

/// Whether the person had this chat, and not one agent with another. If that can't be found
/// out, the chat counts as the person's.
fn is_own(base: &Path, chat: &ChatRef) -> bool {
    let origin = app_of(&chat.path).and_then(|app| Origin::of(base, app, &chat.session));
    let parent = origin.and_then(|origin| origin.parent);
    parent.is_none_or(|parent| parent == chat.session)
}

/// The titles of all chats of one app.
fn titles(base: &Path, app: &Path) -> HashMap<String, String> {
    let path = app.join("conversation_summaries.db");
    if files::stamp(&path).is_none() {
        return HashMap::new();
    }
    let titles = database::read(base, &path, |database| {
        let mut titles = HashMap::new();
        let columns = database.columns("conversation_summaries")?;
        if columns.have(&["conversation_id", "title"]) {
            let query = "SELECT conversation_id, substr(title, 1, 1000)
                         FROM conversation_summaries LIMIT 200000";
            database.each(query, [], |row| {
                if let (Some(id), Some(title)) = (database::text(row, 0), database::text(row, 1)) {
                    titles.insert(id, title);
                }
                Ok(())
            })?;
        }
        Ok(titles)
    });
    titles.unwrap_or_default()
}

/// The folder of a chat from the app's list of recent requests.
fn folder_in_history(base: &Path, app: &Path, session: &str) -> Option<String> {
    let mut lines = Lines::open(base, &app.join("history.jsonl")).ok()?;
    for _ in 0..MOST_HISTORY {
        let (Line::Whole(bytes) | Line::Unfinished(bytes)) = lines.next().ok()?? else {
            continue;
        };
        if let Some(entry) = lines::parse(bytes)
            && text_at(&entry, "/conversationId") == Some(session)
            && let Some(folder) = text_at(&entry, "/workspace")
        {
            return Some(path_of(folder));
        }
    }
    None
}

/// Where a chat came from, as stored in the app's own database of this chat.
struct Origin {
    parent: Option<String>,
    folder: Option<String>,
}

impl Origin {
    fn of(base: &Path, app: &Path, session: &str) -> Option<Self> {
        if !files::is_session(session) {
            return None;
        }
        let path: PathBuf = app.join("conversations").join(format!("{session}.db"));
        files::stamp(&path)?;
        let data = database::read(base, &path, |database| {
            let columns = database.columns("trajectory_metadata_blob")?;
            if !columns.have(&["data"]) {
                return Ok(None);
            }
            let query = format!(
                "SELECT {} FROM trajectory_metadata_blob LIMIT 1",
                columns.get("data")
            );
            database.one(&query, [], |row| {
                Ok(row.get_ref(0)?.as_blob().ok().map(<[u8]>::to_vec))
            })
        });
        Some(Self::from(&data.ok()???))
    }

    /// The data is a message in the format Protocol Buffers. Its field 5 is the id of the chat
    /// that started this one, and field 1 describes the folder.
    fn from(data: &[u8]) -> Self {
        let mut origin = Self {
            parent: None,
            folder: None,
        };
        for (number, value) in fields(data) {
            match number {
                5 => {
                    let id = std::str::from_utf8(value).ok().filter(|id| is_uuid(id));
                    origin.parent = id.map(ToString::to_string);
                }
                1 => {
                    let addresses = fields(value).into_iter();
                    let folder = addresses
                        .filter_map(|(_, value)| std::str::from_utf8(value).ok())
                        .find(|text| text.starts_with("file://"));
                    origin.folder = folder.map(path_of);
                }
                _ => {}
            }
        }
        origin
    }
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(place, byte)| match place {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// The texts and nested messages in a Protocol Buffers message, with their field numbers. Stops
/// where the data makes no sense.
fn fields(mut data: &[u8]) -> Vec<(u64, &[u8])> {
    let mut found = Vec::new();
    while let Some((key, rest)) = varint(data) {
        let part = match key & 7 {
            0 => varint(rest).map(|(_, rest)| (None, rest)),
            1 => rest.split_at_checked(8).map(|(_, rest)| (None, rest)),
            2 => varint(rest).and_then(|(length, rest)| {
                let (value, rest) = rest.split_at_checked(usize::try_from(length).ok()?)?;
                Some((Some(value), rest))
            }),
            5 => rest.split_at_checked(4).map(|(_, rest)| (None, rest)),
            _ => None,
        };
        let Some((value, rest)) = part else { break };
        found.extend(value.map(|value| (key >> 3, value)));
        data = rest;
    }
    found
}

/// A number of variable length: seven bits per byte, the lowest first.
fn varint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut number = 0;
    for (place, byte) in data.iter().take(10).enumerate() {
        number |= u64::from(byte & 0x7F) << (7 * place);
        if byte & 0x80 == 0 {
            return Some((number, data.get(place + 1..)?));
        }
    }
    None
}

/// A folder from an address such as `file:///C:/Users/Ana%20M`. Anything else stays as it is.
fn path_of(address: &str) -> String {
    let Some(path) = address.strip_prefix("file://") else {
        return address.to_string();
    };
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let [first, after @ ..] = rest {
        let code = match rest {
            [b'%', a, b, ..] => std::str::from_utf8(&[*a, *b])
                .ok()
                .and_then(|code| u8::from_str_radix(code, 16).ok()),
            _ => None,
        };
        bytes.push(code.unwrap_or(*first));
        rest = match code {
            Some(_) => after.get(2..).unwrap_or_default(),
            None => after,
        };
    }
    let path = String::from_utf8_lossy(&bytes).into_owned();
    match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => {
            path.trim_start_matches('/').replace('/', "\\")
        }
        _ => path,
    }
}

struct Reading {
    chat: Builder,
    seen: Seen,
    /// Uses of tools without a result yet: the id that the use got here, and the tool's name.
    waiting: VecDeque<(String, String)>,
    /// How many uses there were, to give each an id.
    uses: usize,
}

impl Collector for Reading {
    fn take(&mut self, line: &Value) -> bool {
        let (Some(kind), Some(step)) = (text_at(line, "/type"), line.get("step_index")) else {
            return false;
        };
        let content = text_at(line, "/content").unwrap_or_default();
        // A step that is still running is written again when it is done.
        let is_running = text_at(line, "/status") == Some("RUNNING");
        if is_running || !self.seen.add(&format!("{step} {kind} {content}"), 0) {
            return true;
        }
        let at = line.get("created_at").and_then(time::from_value);
        let source = text_at(line, "/source");
        match kind {
            // The program also creates such steps, with another source.
            "USER_INPUT" if source == Some("USER_EXPLICIT") => {
                self.waiting.clear();
                self.chat.user(&typed(content), at);
            }
            "PLANNER_RESPONSE" if source == Some("MODEL") => {
                self.chat.assistant(content, at.clone());
                let calls = line.get("tool_calls").and_then(Value::as_array);
                for call in calls.into_iter().flatten() {
                    self.call(call, at.clone());
                }
            }
            _ => {
                if let Some((_, tools)) = RESULTS.iter().find(|(result, _)| *result == kind) {
                    let failed = text_at(line, "/status") == Some("ERROR");
                    self.result(tools, content, failed, at);
                }
            }
        }
        true
    }

    fn chat(&mut self) -> &mut Builder {
        &mut self.chat
    }
}

impl Reading {
    fn call(&mut self, call: &Value, at: Option<String>) {
        let name = text_at(call, "/name").unwrap_or("tool");
        let input = match call.get("args") {
            Some(Value::Object(fields)) => Value::Object(readable(fields)),
            _ => Value::Null,
        };
        self.uses += 1;
        let id = self.uses.to_string();
        self.chat.tool(Some(&id), name, &input, at);
        if self.waiting.len() >= MOST_WAITING {
            self.waiting.pop_front();
        }
        self.waiting.push_back((id, name.to_string()));
    }

    /// Adds a result to the oldest use of a tool that it can belong to.
    fn result(&mut self, tools: &[&str], content: &str, failed: bool, at: Option<String>) {
        let has_own_result = |name: &str| RESULTS.iter().any(|(_, tools)| tools.contains(&name));
        let place = self.waiting.iter().position(|(_, name)| match tools {
            [] => !has_own_result(name),
            tools => tools.contains(&name.as_str()),
        });
        let id = place.and_then(|place| self.waiting.remove(place));
        let id = id.as_ref().map(|(id, _)| id.as_str());
        // The step begins with two lines about when it ran.
        let mut output = content;
        while output.starts_with("Created At:") || output.starts_with("Completed At:") {
            output = output.split_once('\n').map_or("", |(_, rest)| rest);
        }
        let output = Value::String(output.to_string());
        self.chat
            .tool_output(id, tools.first().copied(), &output, failed, at);
    }
}

/// What the person typed, without what the program added.
fn typed(content: &str) -> String {
    text::inside(content, "user_request").unwrap_or_else(|| {
        let added = [
            "additional_metadata",
            "user_settings_change",
            "system_message",
        ];
        text::without_tags(content, &added)
    })
}

/// The input of a tool. The shorter transcript stores texts in quotes, as JSON inside JSON. Two
/// of the fields only describe the use for the screen.
fn readable(fields: &Map<String, Value>) -> Map<String, Value> {
    let readable = fields
        .iter()
        .filter(|(name, _)| !matches!(name.as_str(), "toolAction" | "toolSummary"))
        .map(|(name, value)| {
            let quoted = value.as_str().filter(|text| text.starts_with('"'));
            let inner = quoted.and_then(|text| serde_json::from_str::<String>(text).ok());
            (
                name.clone(),
                inner.map_or_else(|| value.clone(), Value::String),
            )
        });
    readable.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_become_folders() {
        assert_eq!(path_of("file:///home/ana/B%C3%BCcher"), "/home/ana/Bücher");
        assert_eq!(path_of("file:///c%3A/Users/Ana%20M"), r"c:\Users\Ana M");
        assert_eq!(path_of("file:///a%2"), "/a%2");
        assert_eq!(path_of("file:///100%/%zz"), "/100%/%zz");
        assert_eq!(path_of("/plain/path"), "/plain/path");
    }

    #[test]
    fn damaged_protocol_buffers_do_no_harm() {
        let message = [&[0x2A, 36][..], b"0f0f0f0f-1111-4222-8333-444455556666"].concat();
        let parent = Origin::from(&message).parent;
        assert_eq!(
            parent.as_deref(),
            Some("0f0f0f0f-1111-4222-8333-444455556666")
        );
        for end in 0..message.len() {
            assert_eq!(Origin::from(&message[..end]).parent, None);
        }
        assert!(fields(&[0xFF; 50]).is_empty());
        assert!(fields(&[0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F]).is_empty());
        assert_eq!(
            fields(&[0x08, 5, 0x12, 1, b'x', 0x1D, 1, 2, 3, 4]),
            [(2, &b"x"[..])]
        );
    }
}
