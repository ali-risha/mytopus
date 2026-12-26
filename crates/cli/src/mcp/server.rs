//! What an agent and this program say to each other, in every version of MCP.
//!
//! Up to 2025-11-25 a connection begins with `initialize`. Since 2026-07-28 there is no beginning
//! any more, and each request says in `_meta` what has to be known about it. Both work here, also
//! side by side.
//!
//! One thread reads, a second one uses the tools, and this one decides and writes. So an agent
//! gets an answer to `ping` while a tool is still working, and the answers never mix.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use mytopus_app::{Answer, ApiError, Code, Session, ToolInfo};
use serde_json::{Map, Value, json};

use super::folder;
use super::lines::{Line, Lines};
use super::message::{
    self, MAX_WEIGHT, Message, NOT_A_MESSAGE, Refusal, Request, UNKNOWN_METHOD, WRONG_PARAMS,
};

/// The version without `initialize`.
pub const STATELESS: &str = "2026-07-28";
/// The versions with it, newest first.
pub const WITH_HANDSHAKE: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Only in these, one line may hold several messages.
const WITH_BATCHES: [&str; 2] = ["2025-03-26", "2024-11-05"];

/// Names in the `_meta` of a message.
pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";
const SUBSCRIPTION: &str = "io.modelcontextprotocol/subscriptionId";

/// The version that was asked for is not one of ours.
const OTHER_VERSION: i64 = -32022;

const MAX_LINE: usize = 8 << 20;
const MAX_WAITING: usize = 1_000;
const MAX_BATCH: usize = 100;
const MAX_SUBSCRIPTIONS: usize = 100;
/// How long an agent may remember the list of tools, in milliseconds. It only changes with an
/// update of Mytopus.
const LIST_IS_GOOD_FOR: u32 = 300_000;

/// When the agent is gone: how long we still begin with requests that it had sent before.
const TIME_TO_BEGIN: Duration = Duration::from_millis(500);
/// And how long we wait for the one that is running, so that nothing is left half done.
const TIME_TO_FINISH: Duration = Duration::from_secs(10);

/// What the tools do. In real life that is the shared memory.
pub trait Tools: Send + Sync + 'static {
    fn call(&self, tool: &str, params: Value) -> Answer<String>;
    /// The agent works in this folder.
    fn set_folder(&self, folder: PathBuf);
}

impl Tools for Session {
    fn call(&self, tool: &str, params: Value) -> Answer<String> {
        Session::call(self, tool, params)
    }

    fn set_folder(&self, folder: PathBuf) {
        Session::set_folder(self, folder);
    }
}

/// Answers the agent until it closes `input`, or until it does not read any more. With
/// `knows_folder` it is not asked for the folder it works in.
pub fn serve<T: Tools>(
    input: impl Read + Send + 'static,
    output: impl Write,
    tools: Arc<T>,
    knows_folder: bool,
) {
    // Whoever sends faster than we work has to wait, so that nothing piles up here.
    let (events, inbox) = mpsc::sync_channel(1);
    let (jobs, work) = mpsc::channel();
    let answers = events.clone();
    let worker = tools.clone();
    thread::spawn(move || read_all(input, &events));
    thread::spawn(move || use_tools(&*worker, &work, &answers));
    let mut server = Server {
        out: output,
        tools,
        jobs,
        knows_folder,
        version: None,
        has_roots: false,
        questions: 0,
        root: None,
        named_folder: false,
        waiting: VecDeque::new(),
        weight: 0,
        running: None,
        batches: HashMap::new(),
        last_batch: 0,
        subscriptions: Vec::new(),
        last_begin: None,
    };
    // An error means that nobody listens any more, and then there is nothing left to do.
    let _ = server.run(&inbox);
}

enum Event {
    Line(Line),
    /// What came out of the running tool.
    Done(Answer<String>),
}

struct Job {
    tool: String,
    params: Value,
}

fn read_all(input: impl Read, events: &SyncSender<Event>) {
    let mut lines = Lines::new(input, MAX_LINE);
    loop {
        let line = lines.read();
        let is_end = line == Line::End;
        if events.send(Event::Line(line)).is_err() || is_end {
            return;
        }
    }
}

fn use_tools(tools: &impl Tools, jobs: &Receiver<Job>, answers: &SyncSender<Event>) {
    for Job { tool, params } in jobs {
        // A mistake of ours in one tool must not end the others.
        let answer = catch_unwind(AssertUnwindSafe(|| tools.call(&tool, params)));
        let answer = answer.unwrap_or_else(|_| {
            let problem = ApiError::new(Code::Internal, "Something went wrong inside Mytopus.");
            Err(problem.hint("Go on without it, and tell the person about it."))
        });
        if answers.send(Event::Done(answer)).is_err() {
            return;
        }
    }
}

/// How a request was sent, which decides what its answer looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Handshake,
    Stateless,
}

/// Where an answer has to go.
struct Ticket {
    id: Value,
    style: Style,
    /// The number of the batch it came with.
    batch: Option<u64>,
}

struct Call {
    ticket: Ticket,
    job: Job,
    weight: usize,
}

struct Running {
    ticket: Ticket,
    /// The agent does not want the answer any more.
    is_cancelled: bool,
}

/// Messages that came in one line get their answers in one line.
struct Batch {
    open: usize,
    answers: Vec<Value>,
}

struct Server<T, W> {
    out: W,
    tools: Arc<T>,
    jobs: Sender<Job>,
    knows_folder: bool,

    /// Agreed on with `initialize`.
    version: Option<&'static str>,
    /// The agent can tell us its folders.
    has_roots: bool,
    /// How often we asked for them. Only the newest question counts.
    questions: u64,
    /// The first folder in the last answer.
    root: Option<PathBuf>,
    /// The model has named a folder itself, with the tool `start`.
    named_folder: bool,

    waiting: VecDeque<Call>,
    /// The weight of everything that waits.
    weight: usize,
    running: Option<Running>,
    batches: HashMap<u64, Batch>,
    last_batch: u64,
    subscriptions: Vec<Value>,
    /// Set once the agent is gone.
    last_begin: Option<Instant>,
}

/// The tools the way the protocol describes them.
fn describe(tool: ToolInfo) -> Value {
    json!({
        "name": tool.name,
        "title": tool.title,
        "description": tool.description,
        "inputSchema": tool.params,
        "annotations": {
            "title": tool.title,
            "readOnlyHint": tool.read_only,
            "destructiveHint": tool.name == "forget",
            // The second time, these say that there is nothing left to do.
            "idempotentHint": tool.read_only || matches!(tool.name, "remember" | "forget"),
            // They only reach the person's own memory.
            "openWorldHint": false,
        },
    })
}

fn who_we_are() -> Value {
    json!({"name": "mytopus", "title": "Mytopus", "version": env!("CARGO_PKG_VERSION")})
}

/// Something the other side wrote, short enough to be repeated.
fn clipped(text: &str) -> String {
    text.chars().take(100).collect()
}

fn unknown_method(method: &str) -> Refusal {
    let message = format!("There is no method {}.", clipped(method));
    Refusal::new(UNKNOWN_METHOD, message)
}

impl<T: Tools, W: Write> Server<T, W> {
    fn run(&mut self, inbox: &Receiver<Event>) -> io::Result<()> {
        let mut end = None;
        while end.is_none() || self.running.is_some() {
            let event = match end {
                None => inbox.recv().ok(),
                Some(end) => {
                    let time = Instant::saturating_duration_since(&end, Instant::now());
                    inbox.recv_timeout(time).ok()
                }
            };
            match event {
                Some(Event::Line(Line::Text(line))) => self.line(&line)?,
                Some(Event::Line(Line::TooLong)) => {
                    let why = "A message can't be longer than 8 MiB.";
                    self.send(&message::error(None, &Refusal::new(NOT_A_MESSAGE, why)))?;
                }
                Some(Event::Line(Line::End)) => {
                    let now = Instant::now();
                    self.last_begin = Some(now + TIME_TO_BEGIN);
                    end = Some(now + TIME_TO_FINISH);
                }
                Some(Event::Done(answer)) => self.done(answer)?,
                None => break,
            }
        }
        for id in mem::take(&mut self.subscriptions) {
            let end = json!({"resultType": "complete", "_meta": {SUBSCRIPTION: id}});
            self.send(&message::result(&id, end))?;
        }
        Ok(())
    }

    fn send(&mut self, message: &Value) -> io::Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        self.out.write_all(line.as_bytes())?;
        self.out.flush()
    }

    fn line(&mut self, line: &[u8]) -> io::Result<()> {
        if line.trim_ascii().is_empty() {
            return Ok(());
        }
        let weight = message::weight(line);
        match message::parse(line) {
            Ok(Value::Array(messages)) => self.batch(messages, weight),
            Ok(message) => self.message(message, None, weight),
            Err(refusal) => self.send(&message::error(None, &refusal)),
        }
    }

    fn batch(&mut self, messages: Vec<Value>, weight: usize) -> io::Result<()> {
        let is_known = self.version.is_some_and(|v| WITH_BATCHES.contains(&v));
        let why = match messages.len() {
            _ if !is_known => "Only one message per line is possible here.",
            0 => "There is no message in this line.",
            1..=MAX_BATCH => "",
            _ => "These are too many messages in one line.",
        };
        if !why.is_empty() {
            return self.send(&message::error(None, &Refusal::new(NOT_A_MESSAGE, why)));
        }
        self.last_batch += 1;
        let number = self.last_batch;
        // One more is open than there are messages, so that the answers wait for the last of them.
        let batch = Batch {
            open: messages.len() + 1,
            answers: Vec::new(),
        };
        self.batches.insert(number, batch);
        let weight = weight / messages.len();
        for message in messages {
            self.message(message, Some(number), weight)?;
        }
        self.settle(Some(number), None)
    }

    /// One message of the agent has got its answer, or does not get one.
    fn settle(&mut self, batch: Option<u64>, answer: Option<Value>) -> io::Result<()> {
        let Some(number) = batch else {
            return answer.map_or(Ok(()), |answer| self.send(&answer));
        };
        let Some(batch) = self.batches.get_mut(&number) else {
            return Ok(());
        };
        batch.answers.extend(answer);
        batch.open -= 1;
        if batch.open > 0 {
            return Ok(());
        }
        let answers = self.batches.remove(&number).map(|batch| batch.answers);
        match answers.filter(|answers| !answers.is_empty()) {
            Some(answers) => self.send(&Value::Array(answers)),
            None => Ok(()),
        }
    }

    fn message(&mut self, value: Value, batch: Option<u64>, weight: usize) -> io::Result<()> {
        match Message::read(value) {
            Message::Request(request) => self.request(request, batch, weight),
            Message::Notification { method, params } => {
                self.notification(&method, &params)?;
                self.settle(batch, None)
            }
            Message::Answer { id, result } => {
                if let Ok(result) = result {
                    self.answer(&id, &result);
                }
                self.settle(batch, None)
            }
            Message::Wrong { id, why } => {
                let error = message::error(id.as_ref(), &why);
                self.settle(batch, Some(error))
            }
        }
    }

    fn request(&mut self, request: Request, batch: Option<u64>, weight: usize) -> io::Result<()> {
        let Request { id, method, params } = request;
        let style = match self.style(&method, &params) {
            Ok(style) => style,
            Err(refusal) => {
                let error = message::error(Some(&id), &refusal);
                return self.settle(batch, Some(error));
            }
        };
        let ticket = Ticket { id, style, batch };
        let result = match (style, method.as_str()) {
            (Style::Handshake, "initialize") => self.initialize(&params),
            (Style::Handshake, "ping") => Ok(json!({})),
            (Style::Stateless, "server/discover") => Ok(discover()),
            (Style::Stateless, "subscriptions/listen") => return self.subscribe(ticket),
            (_, "tools/list") => list(style, &params),
            (_, "tools/call") => return self.tool_call(ticket, params, weight),
            _ => Err(unknown_method(&method)),
        };
        self.reply(&ticket, result)
    }

    fn reply(&mut self, ticket: &Ticket, result: Result<Value, Refusal>) -> io::Result<()> {
        let answer = match result {
            Ok(mut result) => {
                if ticket.style == Style::Stateless {
                    result["resultType"] = "complete".into();
                    result["_meta"] = json!({SERVER: who_we_are()});
                }
                message::result(&ticket.id, result)
            }
            Err(refusal) => message::error(Some(&ticket.id), &refusal),
        };
        self.settle(ticket.batch, Some(answer))
    }

    /// Which way of talking a request uses. Refuses what fits to none of them.
    fn style(&self, method: &str, params: &Map<String, Value>) -> Result<Style, Refusal> {
        let meta = params.get("_meta");
        let version = meta.and_then(|meta| meta.get(VERSION));
        if method == "initialize" {
            return Ok(Style::Handshake);
        }
        match version.map(Value::as_str) {
            Some(Some(STATELESS)) => {
                let capabilities = meta.and_then(|meta| meta.get(CAPABILITIES));
                if capabilities.is_some_and(Value::is_object) {
                    return Ok(Style::Stateless);
                }
                let why = format!("The field {CAPABILITIES} is missing in _meta.");
                return Err(Refusal::new(WRONG_PARAMS, why));
            }
            Some(None) => {
                let why = format!("The field {VERSION} has to be a text.");
                return Err(Refusal::new(WRONG_PARAMS, why));
            }
            // These versions begin with `initialize`, no matter what is in `_meta`.
            Some(Some(version)) if !WITH_HANDSHAKE.contains(&version) => {
                let known: Vec<&str> = versions().collect();
                return Err(Refusal {
                    code: OTHER_VERSION,
                    message: "Unsupported protocol version".into(),
                    data: Some(json!({"supported": known, "requested": clipped(version)})),
                });
            }
            _ => {}
        }
        if self.version.is_some() || method == "ping" {
            return Ok(Style::Handshake);
        }
        let why = format!("Send initialize first, or name the version with {VERSION} in _meta.");
        Err(Refusal::new(WRONG_PARAMS, why))
    }

    fn initialize(&mut self, params: &Map<String, Value>) -> Result<Value, Refusal> {
        let Some(asked) = params.get("protocolVersion").and_then(Value::as_str) else {
            return Err(Refusal::new(
                WRONG_PARAMS,
                "The protocolVersion is missing.",
            ));
        };
        let known = WITH_HANDSHAKE.into_iter().find(|version| *version == asked);
        let version = known.unwrap_or(WITH_HANDSHAKE[0]);
        self.version = Some(version);
        let roots = params.get("capabilities").and_then(|c| c.get("roots"));
        self.has_roots = roots.is_some_and(Value::is_object);
        Ok(json!({
            "protocolVersion": version,
            "capabilities": {"tools": {}},
            "serverInfo": who_we_are(),
            "instructions": Session::instructions(),
        }))
    }

    fn notification(&mut self, method: &str, params: &Map<String, Value>) -> io::Result<()> {
        match method {
            "notifications/cancelled" => match params.get("requestId") {
                Some(id) => self.cancel(id),
                None => Ok(()),
            },
            "notifications/initialized" | "notifications/roots/list_changed" => self.ask_folder(),
            _ => Ok(()),
        }
    }

    fn ask_folder(&mut self) -> io::Result<()> {
        if self.knows_folder || !self.has_roots {
            return Ok(());
        }
        self.questions += 1;
        let id = self.question();
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "roots/list"}))
    }

    /// The id of our newest question.
    fn question(&self) -> String {
        format!("folder-{}", self.questions)
    }

    /// The only thing we ever ask for are the folders.
    fn answer(&mut self, id: &Value, result: &Value) {
        if self.questions == 0 || *id != self.question() {
            return;
        }
        let roots = result.get("roots").and_then(Value::as_array);
        let roots = roots.into_iter().flatten();
        let first = roots
            .filter_map(|root| root.get("uri").and_then(Value::as_str))
            .find_map(folder::read);
        if first.is_none() || first == self.root {
            return;
        }
        // What the model says about its folder is more exact than the first one in a list. But if
        // that one changes later, the agent has moved on to something else.
        let is_known_better = self.root.is_none() && self.named_folder;
        self.root.clone_from(&first);
        if let Some(folder) = first.filter(|_| !is_known_better) {
            self.tools.set_folder(folder);
        }
    }

    /// Nothing changes while we run, so there is nothing to tell. But who asks for news gets the
    /// answer that the protocol wants, and one at the end.
    fn subscribe(&mut self, ticket: Ticket) -> io::Result<()> {
        if self.subscriptions.len() >= MAX_SUBSCRIPTIONS {
            let why = Refusal::new(message::INTERNAL, "These are too many subscriptions.");
            return self.reply(&ticket, Err(why));
        }
        let params = json!({"_meta": {SUBSCRIPTION: ticket.id}, "notifications": {}});
        self.subscriptions.push(ticket.id);
        let method = "notifications/subscriptions/acknowledged";
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn tool_call(
        &mut self,
        ticket: Ticket,
        mut params: Map<String, Value>,
        weight: usize,
    ) -> io::Result<()> {
        let refuse = |why: String| Err(Refusal::new(WRONG_PARAMS, why));
        let Some(Value::String(tool)) = params.remove("name") else {
            return self.reply(&ticket, refuse("The name of the tool is missing.".into()));
        };
        if !Session::tools().iter().any(|known| known.name == tool) {
            let why = format!("Unknown tool: {}", clipped(&tool));
            return self.reply(&ticket, refuse(why));
        }
        let params = match params.remove("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(params @ Value::Object(_)) => params,
            Some(_) => {
                let why = "The arguments have to be a JSON object.";
                return self.reply(&ticket, refuse(why.into()));
            }
        };
        if self.waiting.len() >= MAX_WAITING || self.weight.saturating_add(weight) > MAX_WEIGHT {
            let problem = ApiError::new(Code::NotAllowed, "Too many requests are waiting.");
            let problem = problem.hint("Try it again when some of them have got an answer.");
            return self.reply(&ticket, Ok(tool_result(Err(problem))));
        }
        self.named_folder |= tool == "start" && params.get("folder").is_some_and(Value::is_string);
        self.weight += weight;
        self.waiting.push_back(Call {
            ticket,
            job: Job { tool, params },
            weight,
        });
        self.begin()
    }

    /// Starts the next tool, if none is running.
    fn begin(&mut self) -> io::Result<()> {
        if self.last_begin.is_some_and(|last| Instant::now() > last) {
            self.waiting.clear();
        }
        if self.running.is_some() {
            return Ok(());
        }
        let Some(call) = self.waiting.pop_front() else {
            return Ok(());
        };
        self.weight = self.weight.saturating_sub(call.weight);
        self.running = Some(Running {
            ticket: call.ticket,
            is_cancelled: false,
        });
        let is_gone = |_| io::ErrorKind::BrokenPipe.into();
        self.jobs.send(call.job).map_err(is_gone)
    }

    fn done(&mut self, answer: Answer<String>) -> io::Result<()> {
        if let Some(Running {
            ticket,
            is_cancelled,
        }) = self.running.take()
        {
            if is_cancelled {
                self.settle(ticket.batch, None)?;
            } else {
                self.reply(&ticket, Ok(tool_result(answer)))?;
            }
        }
        self.begin()
    }

    /// The agent does not want an answer to this request any more, so it doesn't get one.
    fn cancel(&mut self, id: &Value) -> io::Result<()> {
        self.subscriptions.retain(|known| known != id);
        if let Some(at) = self.waiting.iter().position(|call| call.ticket.id == *id)
            && let Some(call) = self.waiting.remove(at)
        {
            self.weight = self.weight.saturating_sub(call.weight);
            return self.settle(call.ticket.batch, None);
        }
        // What a tool has begun, it finishes. Half a change would be worse.
        if let Some(running) = &mut self.running
            && running.ticket.id == *id
        {
            running.is_cancelled = true;
        }
        Ok(())
    }
}

fn versions() -> impl Iterator<Item = &'static str> {
    [STATELESS].into_iter().chain(WITH_HANDSHAKE)
}

fn discover() -> Value {
    let versions: Vec<&str> = versions().collect();
    json!({
        "supportedVersions": versions,
        "capabilities": {"tools": {}},
        "instructions": Session::instructions(),
        "ttlMs": LIST_IS_GOOD_FOR,
        "cacheScope": "public",
    })
}

fn list(style: Style, params: &Map<String, Value>) -> Result<Value, Refusal> {
    if params.get("cursor").is_some_and(|cursor| !cursor.is_null()) {
        let why = "All tools are on the first page, so there is no cursor.";
        return Err(Refusal::new(WRONG_PARAMS, why));
    }
    let tools: Vec<Value> = Session::tools().into_iter().map(describe).collect();
    let mut result = json!({"tools": tools});
    if style == Style::Stateless {
        result["ttlMs"] = LIST_IS_GOOD_FOR.into();
        // The list is the same for everybody.
        result["cacheScope"] = "public".into();
    }
    Ok(result)
}

/// An error of a tool is a normal result for the protocol, so that the model gets to read it.
fn tool_result(answer: Answer<String>) -> Value {
    let is_error = answer.is_err();
    let text = answer.unwrap_or_else(|problem| match problem.hint {
        Some(hint) => format!("{}\n{hint}", problem.message),
        None => problem.message,
    });
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

#[cfg(test)]
mod tests;
