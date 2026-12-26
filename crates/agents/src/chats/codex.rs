//! Chats of Codex: `sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl` below `~/.codex`.
//! Codex packs older ones (`.jsonl.zst`) and moves archived ones to `archived_sessions`.
//!
//! What is known about the format comes from the source code of Codex itself, `openai/codex`.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use mytopus_core::chat::{Chat, Role};
use serde_json::Value;

use super::builder::Builder;
use super::lines::{self, Collector, Line, Lines};
use super::text::{self, text_at};
use super::{files, time};
use crate::{AgentError, ChatReader, ChatRef, Machine};

pub struct Codex;

const AGENT: &str = "codex";

/// Texts that look like messages of the person, but were written by the program. A text belongs
/// here if it has both this beginning and this end.
const NOT_TYPED: &[(&str, &str)] = &[
    ("<environment_context>", "</environment_context>"),
    (
        "<environments_instructions>",
        "</environments_instructions>",
    ),
    ("<user_instructions>", "</user_instructions>"),
    ("# agents.md instructions", "</instructions>"),
    ("<skill>", "</skill>"),
    ("<user_shell_command>", "</user_shell_command>"),
    ("<turn_aborted>", "</turn_aborted>"),
    ("<subagent_notification>", "</subagent_notification>"),
    ("<codex_internal_context", "</codex_internal_context>"),
    ("<goal_context>", "</goal_context>"),
    ("<recommended_plugins>", "</recommended_plugins>"),
    ("<hook_prompt", "</hook_prompt>"),
    ("warning: the maximum number of unified exec processes", ""),
    ("warning: apply_patch was requested via", ""),
    (
        "warning: your account was flagged for potentially high-risk",
        "",
    ),
];

/// Editors put the open files before the person's own words, which follow after this line.
const REQUEST: &str = "## My request for Codex:";

/// How often a person can go back in a chat before its beginning is no longer looked for.
const MOST_BEGINNINGS: usize = 50;
/// Most requests of the person that can be taken back.
const MOST_TURNS: usize = 100_000;
/// Most titles that are read.
const MOST_TITLES: usize = 200_000;

impl ChatReader for Codex {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let base = machine.dir("CODEX_HOME", ".codex");
        let mut newest = BTreeMap::new();
        for rollout in rollouts(&base)? {
            match newest.entry(rollout.chat.clone()) {
                Entry::Vacant(place) => {
                    place.insert(rollout);
                }
                Entry::Occupied(mut place) => {
                    if rollout.age() > place.get().age() {
                        place.insert(rollout);
                    }
                }
            }
        }
        let titles = titles(&base);
        let newest: Vec<_> = newest.into_values().collect();
        Ok(files::find(&newest, |rollout| {
            let mut chat = files::chat(&rollout.chat, &rollout.path)?;
            if let Some(title) = titles.get(&rollout.chat) {
                let title = files::fingerprint(title.as_bytes());
                chat.stamp = format!("{}-{title}", chat.stamp);
            }
            let is_own = meta(&chat.path).is_none_or(|meta| is_own(&meta));
            is_own.then_some(chat)
        }))
    }

    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let base = machine.dir("CODEX_HOME", ".codex");
        let path = present_form(&chat.path);
        files::check(&base, &path)?;
        let mut reading = Reading {
            chat: Builder::new(AGENT, &chat.session),
            line: 0,
            end: u64::MAX,
            has_meta: false,
            stretch: Stretch::default(),
            turns: VecDeque::new(),
            has_turns: false,
            turn_is_open: false,
        };
        for beginning in beginnings(&base, &path) {
            reading.line = 0;
            reading.end = beginning.end;
            let found = beginning.path.is_some_and(|path| {
                // A damaged beginning must not hide the rest.
                lines::read(&base, &path, &mut reading).is_ok()
            });
            if !found {
                reading
                    .chat
                    .note("Mytopus could not read the beginning of this chat.");
            }
        }
        reading.line = 0;
        reading.end = u64::MAX;
        lines::read(&base, &path, &mut reading)?;
        if let Some(title) = titles(&base).get(&chat.session) {
            reading.chat.title(title);
        }
        Ok(reading.chat.finish())
    }
}

/// One file of a chat. A chat gets a new file when the person goes back to an earlier point.
struct Rollout {
    chat: String,
    /// The id of this file. For the first file of a chat, it is the id of the chat.
    id: String,
    time: String,
    is_archived: bool,
    is_packed: bool,
    path: PathBuf,
}

impl Rollout {
    /// From a name such as `rollout-2026-05-01T10-00-00-<chat>.jsonl`, or `…-<chat>_<id>.jsonl`.
    fn of(entry: &files::Entry, is_archived: bool) -> Option<Self> {
        let name = entry.name.strip_prefix("rollout-")?;
        let plain = name.strip_suffix(".zst");
        let name = plain.unwrap_or(name).strip_suffix(".jsonl")?;
        let (time, ids) = name.split_at_checked("2026-05-01T10-00-00".len())?;
        let ids = ids.strip_prefix('-')?;
        let (chat, id) = ids.split_once('_').unwrap_or((ids, ids));
        Some(Self {
            chat: chat.to_string(),
            id: id.to_string(),
            time: time.to_string(),
            is_archived,
            is_packed: plain.is_some(),
            path: entry.path.clone(),
        })
    }

    /// The file with the highest value holds the present state of the chat.
    fn age(&self) -> (bool, &str, &str, bool) {
        (!self.is_archived, &self.time, &self.id, !self.is_packed)
    }
}

fn rollouts(base: &Path) -> Result<Vec<Rollout>, AgentError> {
    let mut found = Vec::new();
    for (name, is_archived) in [("sessions", false), ("archived_sessions", true)] {
        if let Some(folder) = files::below(base, &[name])? {
            collect(&folder, is_archived, 3, &mut found);
        }
    }
    Ok(found)
}

/// Looks through a folder and, for year, month and day, a few levels deeper.
fn collect(folder: &Path, is_archived: bool, deeper: usize, found: &mut Vec<Rollout>) {
    for entry in files::entries(folder) {
        if entry.is_folder && deeper > 0 {
            collect(&entry.path, is_archived, deeper - 1, found);
        } else if !entry.is_folder {
            found.extend(Rollout::of(&entry, is_archived));
        }
    }
}

/// The path of a chat file as it is now. Codex may have packed or unpacked it since it was
/// listed.
fn present_form(path: &Path) -> PathBuf {
    if fs::symlink_metadata(path).is_ok() {
        return path.to_path_buf();
    }
    let other = match path.extension().is_some_and(|end| end == "zst") {
        true => path.with_extension(""),
        false => path.with_extension("jsonl.zst"),
    };
    match fs::symlink_metadata(&other) {
        Ok(_) => other,
        Err(_) => path.to_path_buf(),
    }
}

/// What the first line of a file says about the chat. The way to the file must have been checked.
fn meta(path: &Path) -> Option<Value> {
    let line = lines::first(path)?;
    match text_at(&line, "/type") {
        Some("session_meta") => line.get("payload").cloned(),
        _ => None,
    }
}

/// Whether the person had this chat. Codex also has chats with itself: subagents, reviews of its
/// own actions, and tidying up its memory.
fn is_own(meta: &Value) -> bool {
    let source = meta.get("source").filter(|source| !source.is_null());
    let by_itself = |kind: &str| {
        source.is_some_and(|source| source.get(kind).is_some() || source.as_str() == Some(kind))
    };
    let purpose = text_at(meta, "/thread_source").unwrap_or("user");
    let has_parent = text_at(meta, "/parent_thread_id").is_some();
    !(by_itself("subagent")
        || by_itself("internal")
        || matches!(
            purpose,
            "subagent" | "guardian_review" | "memory_consolidation"
        )
        || (source.is_none() && has_parent))
}

/// The part of an earlier file that belongs to a chat. Without a path, it is gone.
struct Beginning {
    path: Option<PathBuf>,
    /// The number of the first line that no longer belongs to the chat.
    end: u64,
}

/// When a person goes back to an earlier point, the new file only says where the beginning is.
/// Returns all beginnings, the oldest first.
fn beginnings(base: &Path, path: &Path) -> Vec<Beginning> {
    let mut found: Vec<Beginning> = Vec::new();
    let mut known = None;
    let mut current = path.to_path_buf();
    while found.len() < MOST_BEGINNINGS
        && let Some(meta) = meta(&current)
        && let Some(id) = text_at(&meta, "/history_base/thread_id")
        && let Some(end) = meta
            .pointer("/history_base/end_ordinal_exclusive")
            .and_then(Value::as_u64)
    {
        let known = known.get_or_insert_with(|| rollouts(base).unwrap_or_default());
        let rollout = known.iter().filter(|rollout| rollout.id == id);
        let next = rollout.max_by_key(|rollout| rollout.age());
        let next = next.map(|rollout| rollout.path.clone());
        // A file that refers to itself, directly or not, was damaged or made to trick us.
        let next = next.filter(|next| {
            next != path && found.iter().all(|known| known.path.as_ref() != Some(next))
        });
        found.push(Beginning {
            path: next.clone(),
            end,
        });
        match next {
            Some(next) => current = next,
            None => break,
        }
    }
    found.reverse();
    found
}

/// The names that chats have in the list of Codex, by the id of the chat.
fn titles(base: &Path) -> HashMap<String, String> {
    let mut titles = HashMap::new();
    let Ok(mut lines) = Lines::open(base, &base.join("session_index.jsonl")) else {
        return titles;
    };
    while let Ok(Some(line)) = lines.next() {
        let (Line::Whole(bytes) | Line::Unfinished(bytes)) = line else {
            continue;
        };
        if let Some(entry) = lines::parse(bytes)
            && let Some(id) = text_at(&entry, "/id")
            && let Some(title) = text_at(&entry, "/thread_name").filter(|t| !t.trim().is_empty())
            && titles.len() < MOST_TITLES
        {
            // New names are added at the end of the file.
            titles.insert(id.to_string(), title.to_string());
        }
    }
    titles
}

struct Reading {
    chat: Builder,
    /// Number of the line, and of the first one that no longer belongs to the chat.
    line: u64,
    end: u64,
    has_meta: bool,
    stretch: Stretch,
    /// Message numbers of the person's requests, so that they can be taken back.
    turns: VecDeque<usize>,
    has_turns: bool,
    turn_is_open: bool,
}

/// Codex writes most messages down twice: as they were sent to or from the AI model, and as they
/// were shown on the screen. For the person's words the screen is better, because the model also
/// gets what the program adds. For the assistant's words the model is better, because it is
/// always there.
///
/// This describes the messages by the same author since the last one by somebody else.
#[derive(Default)]
struct Stretch {
    role: Option<Role>,
    has_better: bool,
    /// Number of the first message that only counts until a better one comes.
    worse_from: Option<usize>,
}

impl Collector for Reading {
    fn take(&mut self, line: &Value) -> bool {
        let number = line.get("ordinal").and_then(Value::as_u64);
        let number = number.unwrap_or(self.line);
        self.line += 1;
        if number >= self.end {
            return true;
        }
        let at = line.get("timestamp").and_then(time::from_value);
        let payload = line.get("payload").filter(|payload| payload.is_object());
        match (text_at(line, "/type"), payload) {
            (Some("session_meta"), Some(meta)) => self.start(meta),
            (Some("response_item"), Some(item)) => self.item(item, at),
            (Some("event_msg"), Some(event)) => self.event(event, at),
            // Settings, statistics and other notes.
            (Some(_), Some(_)) => {}
            // The first versions wrote items without anything around them.
            (Some("message"), None) if text_at(line, "/role").is_some() => self.item(line, at),
            (Some("function_call" | "function_call_output"), None) => self.item(line, at),
            _ => return false,
        }
        true
    }

    fn chat(&mut self) -> &mut Builder {
        &mut self.chat
    }
}

impl Reading {
    fn start(&mut self, meta: &Value) {
        // A chat that was made from another one also contains that one's first line.
        if self.has_meta {
            return;
        }
        self.has_meta = true;
        if let Some(folder) = text_at(meta, "/cwd") {
            self.chat.folder(folder);
        }
        let started = meta.get("timestamp").and_then(time::from_value);
        self.chat.times(started, None);
    }

    /// Something that was sent to or came from the AI model.
    fn item(&mut self, item: &Value, at: Option<String>) {
        let part = |name| item.get(name).unwrap_or(&Value::Null);
        let id = text_at(item, "/call_id");
        let mut tool = |name: &str, input: &Value| {
            self.stretch = Stretch::default();
            self.chat.tool(id, name, input, at.clone());
        };
        match text_at(item, "/type").unwrap_or_default() {
            "function_call" => tool(&tool_name(item), part("arguments")),
            "custom_tool_call" => tool(&tool_name(item), part("input")),
            "local_shell_call" => tool("shell", part("action")),
            "web_search_call" => tool("web_search", part("action")),
            "image_generation_call" => tool("image_generation", part("revised_prompt")),
            "function_call_output" | "custom_tool_call_output" => {
                self.stretch = Stretch::default();
                let name = text_at(item, "/name");
                self.chat.tool_output(id, name, part("output"), false, at);
            }
            "message" => match text_at(item, "/role") {
                Some("user") => {
                    let texts = text::blocks(part("content"));
                    let typed: Vec<&str> = texts.into_iter().map(typed).collect();
                    self.words(Role::User, &typed.join("\n"), at, false);
                }
                Some("assistant") => {
                    let text = text::blocks(part("content")).join("\n");
                    self.words(Role::Assistant, &text, at, true);
                }
                // Instructions by the program.
                _ => {}
            },
            // Hidden reasoning, messages between agents, and kinds that are not known.
            _ => {}
        }
    }

    /// Something that was shown on the screen.
    fn event(&mut self, event: &Value, at: Option<String>) {
        let content = event.pointer("/item/content").unwrap_or(&Value::Null);
        match text_at(event, "/type").unwrap_or_default() {
            "user_message" if text_at(event, "/kind").is_none_or(|kind| kind == "plain") => {
                let text = typed(text_at(event, "/message").unwrap_or_default());
                let has = |name| {
                    let list = event.get(name).and_then(Value::as_array);
                    list.is_some_and(|list| !list.is_empty())
                };
                let text = match text.is_empty() && (has("images") || has("local_images")) {
                    true => "[picture]",
                    false => text,
                };
                self.words(Role::User, text, at, true);
            }
            "agent_message" => {
                let text = text_at(event, "/message").unwrap_or_default();
                self.words(Role::Assistant, text, at, false);
            }
            "item_completed" => match text_at(event, "/item/type") {
                Some("UserMessage") => {
                    let texts = text::blocks(content);
                    let typed: Vec<&str> = texts.iter().map(|text| typed(text)).collect();
                    let text = match text::attachment(content) {
                        Some(attachment) if texts.is_empty() => attachment.to_string(),
                        _ => typed.join("\n"),
                    };
                    self.words(Role::User, &text, at, true);
                }
                Some("AgentMessage") => {
                    let text = text::blocks(content).join("\n");
                    self.words(Role::Assistant, &text, at, false);
                }
                _ => {}
            },
            "task_started" | "turn_started" => {
                self.has_turns = true;
                self.turn_is_open = true;
                self.stretch = Stretch::default();
            }
            "thread_rolled_back" => {
                let count = event.get("num_turns").and_then(Value::as_u64);
                self.undo(count.unwrap_or(0));
            }
            _ => {}
        }
    }

    fn words(&mut self, role: Role, text: &str, at: Option<String>, is_better: bool) {
        if self.stretch.role != Some(role) {
            self.stretch = Stretch {
                role: Some(role),
                ..Stretch::default()
            };
        }
        if is_better {
            self.stretch.has_better = true;
            if let Some(number) = self.stretch.worse_from.take() {
                self.chat.undo_from(number);
                while self.turns.back().is_some_and(|turn| *turn > number) {
                    self.turns.pop_back();
                }
            }
        } else if self.stretch.has_better {
            return;
        }
        let number = self.chat.len();
        match role {
            Role::User => self.chat.user(text, at),
            _ => self.chat.assistant(text, at),
        }
        if self.chat.len() == number {
            return;
        }
        if !is_better {
            self.stretch.worse_from.get_or_insert(number);
        }
        // What the person writes while the assistant is working belongs to the same request.
        let is_request = role == Role::User && (self.turn_is_open || !self.has_turns);
        if is_request && self.turns.back() != Some(&number) {
            self.turn_is_open = false;
            if self.turns.len() >= MOST_TURNS {
                self.turns.pop_front();
            }
            self.turns.push_back(number);
        }
    }

    /// The person took back their last requests, with everything that followed.
    fn undo(&mut self, count: u64) {
        let count = usize::try_from(count).unwrap_or(usize::MAX);
        let kept = self.turns.len().saturating_sub(count);
        if let Some(number) = self.turns.get(kept) {
            self.chat.undo_from(*number);
            self.turns.truncate(kept);
            self.stretch = Stretch::default();
        }
    }
}

/// Tools of other programs have the name of the program in front.
fn tool_name(item: &Value) -> String {
    let name = text_at(item, "/name").unwrap_or("tool");
    match text_at(item, "/namespace") {
        Some(program) => format!("{program} {name}"),
        None => name.to_string(),
    }
}

/// What the person typed, or nothing if the program wrote this text.
fn typed(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with("# ")
        && let Some((_, request)) = text.split_once(REQUEST)
    {
        return request.trim();
    }
    let has = |part: Option<&str>, wanted: &str| {
        part.is_some_and(|part| part.eq_ignore_ascii_case(wanted))
    };
    let by_program = NOT_TYPED.iter().any(|(start, end)| {
        let from = text.len().saturating_sub(end.len());
        has(text.get(..start.len()), start) && has(text.get(from..), end)
    });
    if by_program { "" } else { text }
}
