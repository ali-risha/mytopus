//! A tool that is a server on the web.
//!
//! The agent talks to us as if we were the tool, and we pass every message on together with the
//! login, which the agent itself never sees. Both ways of talking work: with a session that begins
//! with `initialize`, and the one without since version 2026-07-28. We don't translate between
//! them, because agents that know both also try both.

mod ask;
#[cfg(test)]
pub mod pretend;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use mytopus_app::Answer;
use serde_json::{Map, Value, json};
use ureq::Agent;

use self::ask::{Found, INITIALIZE, Session, Stream};
use super::headers::Param;
use super::http::{Server, Trouble};
use crate::mcp::lines::{Line, Lines};
use crate::mcp::message::{self, INTERNAL, Message, NOT_A_MESSAGE, Refusal, Request, parse};

/// The most bytes of one message, in both directions.
const MAX_MESSAGE: usize = 16 << 20;
/// How many answers an agent can wait for at the same time.
const MAX_OPEN: usize = 32;
/// How many connections are kept for later.
const MAX_IDLE: usize = 4;

/// How long the last answers may take once the agent has closed our input.
const TIME_TO_FINISH: Duration = Duration::from_secs(10);
const TIME_TO_LEAVE: Duration = Duration::from_secs(1);
/// How long the server may take for a message that needs no answer.
const TIME_TO_TELL: Duration = Duration::from_secs(30);

/// Lets the agent use this server until it closes our input.
pub fn run(
    name: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
    logins: &[String],
) -> Answer<ExitCode> {
    let server = Server::new(name, url, headers, logins)?;
    let bridge = Arc::new(Bridge::new(server, Box::new(io::stdout())));
    bridge.serve(io::stdin());
    Ok(ExitCode::SUCCESS)
}

/// A request that has no answer yet.
struct Open {
    /// Tells it apart from another request with the same id.
    number: usize,
    /// Closing it gives the request up. Nothing is left here once the answer is on its way.
    connection: Option<Agent>,
    has_session: bool,
    /// Nobody waits for the end of a subscription.
    is_subscription: bool,
}

struct Bridge {
    server: Server,
    output: Mutex<Box<dyn Write + Send>>,
    /// The requests without an answer, by their id.
    open: Mutex<HashMap<String, Open>>,
    /// Somebody has got an answer.
    answered: Condvar,
    count: AtomicUsize,
    /// Connections that can be used again.
    idle: Mutex<Vec<Agent>>,
    /// How many streams are read to their end, only to use their connection again.
    ending: AtomicUsize,
    /// For everything that needs no answer.
    side: Agent,
    session: Mutex<Session>,
    renewing: Mutex<()>,
    /// The stream in which the server can say something without being asked.
    listener: Mutex<Option<Agent>>,
    /// Which arguments of which tool are repeated in headers.
    params: Mutex<HashMap<String, Vec<Param>>>,
}

/// A thread that breaks down leaves everything in order, so the others can go on.
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Bridge {
    fn new(server: Server, output: Box<dyn Write + Send>) -> Self {
        Self {
            side: server.connection(),
            server,
            output: Mutex::new(output),
            open: Mutex::default(),
            answered: Condvar::new(),
            count: AtomicUsize::new(0),
            idle: Mutex::default(),
            ending: AtomicUsize::new(0),
            session: Mutex::default(),
            renewing: Mutex::default(),
            listener: Mutex::default(),
            params: Mutex::default(),
        }
    }

    fn serve(self: &Arc<Self>, input: impl Read) {
        let mut lines = Lines::new(input, MAX_MESSAGE);
        loop {
            match lines.read() {
                Line::Text(text) if text.trim_ascii().is_empty() => {}
                Line::Text(text) => self.pass_on(text),
                Line::TooLong => {
                    let why = "A message can't be longer than 16 MiB.";
                    self.refuse(None, &Refusal::new(NOT_A_MESSAGE, why));
                }
                Line::End => break,
            }
        }
        self.end();
    }

    /// Takes one message of the agent.
    fn pass_on(self: &Arc<Self>, text: Vec<u8>) {
        let message = match parse(&text) {
            Ok(message) => Message::read(message),
            Err(why) => Message::Wrong { id: None, why },
        };
        // The server gets the text as it is. To write it anew could change numbers.
        let text = String::from_utf8_lossy(&text);
        match message {
            Message::Request(request) => self.begin(request, text.into_owned()),
            Message::Notification { method, params } => self.notify(&method, &params, &text),
            Message::Answer { .. } => self.tell(&self.headers("", &Map::new()), &text),
            Message::Wrong { id, why } => self.refuse(id.as_ref(), &why),
        }
    }

    /// One line for the agent.
    fn write(&self, line: &str) {
        let mut output = lock(&self.output);
        // If nobody reads any more, our input ends as well.
        let _ = writeln!(output, "{line}").and_then(|()| output.flush());
    }

    fn refuse(&self, id: Option<&Value>, why: &Refusal) {
        self.write(&message::error(id, why).to_string());
    }

    /// Every request gets a thread of its own, so that a slow one is not in the way of others.
    fn begin(self: &Arc<Self>, request: Request, text: String) {
        // An agent that uses an id again does not wait for the first answer any more.
        self.give_up(&request.id);
        if lock(&self.open).len() >= MAX_OPEN {
            let why = "This tool is still busy with too many other requests.";
            return self.refuse(Some(&request.id), &Refusal::new(INTERNAL, why));
        }
        let connection = lock(&self.idle).pop();
        let connection = connection.unwrap_or_else(|| self.server.connection());
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        let open = Open {
            number,
            connection: Some(connection.clone()),
            has_session: ask::stateless_version(&request.method, &request.params).is_none(),
            is_subscription: request.method == "subscriptions/listen",
        };
        lock(&self.open).insert(request.id.to_string(), open);
        // Nothing else is allowed before this answer, and not every agent waits for it.
        if request.method == INITIALIZE {
            return self.answer(&request, &text, connection, number);
        }
        let id = request.id.clone();
        let bridge = Arc::clone(self);
        let work = move || bridge.answer(&request, &text, connection, number);
        if thread::Builder::new().spawn(work).is_err() {
            let trouble = Trouble::failed("This computer is too busy for another request.");
            self.close(&id, number, Err(trouble));
        }
    }

    fn answer(self: &Arc<Self>, request: &Request, text: &str, connection: Agent, number: usize) {
        // A mistake of ours in one request must not leave the agent waiting.
        let work = AssertUnwindSafe(|| self.ask(&connection, request, text));
        let found = catch_unwind(work)
            .unwrap_or_else(|_| Err(Trouble::failed("Something went wrong inside Mytopus.")));
        if let Some(rest) = self.close(&request.id, number, found) {
            self.keep(connection, rest);
        }
    }

    /// Gives the agent its answer, if it still waits for it. What comes back is left of the
    /// stream, and says that the connection is still good.
    fn close(
        &self,
        id: &Value,
        number: usize,
        found: Result<Found, Trouble>,
    ) -> Option<Option<Stream>> {
        let key = id.to_string();
        let is_ours = |open: &&mut Open| open.number == number;
        // From now on nobody can give it up any more.
        lock(&self.open)
            .get_mut(&key)
            .filter(is_ours)?
            .connection
            .take()?;
        let rest = match found {
            Ok(found) => {
                self.write(&found.line);
                Some(found.rest)
            }
            Err(trouble) => {
                let error = trouble.into_error();
                self.write(&json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string());
                None
            }
        };
        // Only now, because the program may end when nothing is open any more.
        let mut open = lock(&self.open);
        if open.get_mut(&key).filter(is_ours).is_some() {
            open.remove(&key);
        }
        self.answered.notify_all();
        rest
    }

    /// Keeps a connection for the next request. Before that, the server has to be done with it.
    fn keep(&self, connection: Agent, rest: Option<Stream>) {
        if let Some(mut rest) = rest {
            // A server that never ends its streams must not use up our threads.
            let is_free = self.ending.fetch_add(1, Ordering::Relaxed) < MAX_IDLE;
            while is_free && matches!(rest.next(), Ok(Some(_))) {}
            self.ending.fetch_sub(1, Ordering::Relaxed);
            if !is_free {
                return;
            }
        }
        let mut idle = lock(&self.idle);
        if idle.len() < MAX_IDLE {
            idle.push(connection);
        }
    }

    /// Takes back a request, if it has no answer yet. Says whether it belonged to a session.
    fn give_up(&self, id: &Value) -> Option<bool> {
        let key = id.to_string();
        let mut all = lock(&self.open);
        let connection = all.get_mut(&key)?.connection.take()?;
        let open = all.remove(&key)?;
        drop(all);
        self.answered.notify_all();
        connection.shutdown();
        Some(open.has_session)
    }

    fn notify(self: &Arc<Self>, method: &str, params: &Map<String, Value>, text: &str) {
        if method == "notifications/cancelled" {
            let id = params.get("requestId").unwrap_or(&Value::Null);
            // Without a session, the server learns about it from the closed connection.
            if self.give_up(id) != Some(true) {
                return;
            }
        }
        self.tell(&self.headers(method, params), text);
        if method == "notifications/initialized" {
            self.listen();
        }
    }

    /// The agent has closed our input. What it still waits for may finish.
    fn end(&self) {
        let is_busy = |open: &mut HashMap<String, Open>| {
            let mut all = open.values();
            all.any(|open| !open.is_subscription)
        };
        let open = lock(&self.open);
        drop(
            self.answered
                .wait_timeout_while(open, TIME_TO_FINISH, is_busy),
        );
        self.leave(TIME_TO_LEAVE);
    }
}
