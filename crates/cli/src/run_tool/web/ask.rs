//! How a message gets to the server, and how its answer comes back.

use std::io::ErrorKind;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use ureq::http::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use ureq::{Agent, BodyReader};

use super::super::events::Events;
use super::super::headers::{add_params, encode, params};
use super::super::http::{
    Form, LONGEST_SILENCE, Trouble, broke_off, form, not_understood, read, too_big,
};
use super::{Bridge, MAX_MESSAGE, TIME_TO_TELL, lock};
use crate::mcp::message::{BROKEN, Request, parse};
use crate::mcp::server::{VERSION, WITH_HANDSHAKE};

pub const INITIALIZE: &str = "initialize";

/// Names of headers.
const SESSION: &str = "mcp-session-id";
const PROTOCOL: &str = "mcp-protocol-version";
const METHOD: &str = "mcp-method";
const NAME: &str = "mcp-name";
const LAST_EVENT: &str = "last-event-id";

/// The headers do not fit to the message.
const WRONG_HEADERS: i64 = -32020;

/// Some servers only wake up when somebody comes.
const TIME_TO_BEGIN: Duration = Duration::from_secs(120);
/// How often we try to go on with a stream that broke off.
const MAX_TRIES: u32 = 3;
/// How often in a row the listener may hear nothing before it gives up.
const MAX_SILENT: u32 = 5;
/// A stream that was open for this long was a good one, even if nothing came.
const GOOD_STREAM: Duration = Duration::from_secs(5);
/// How long we wait before the next try, if the server has no wish of its own.
const PAUSE: Duration = Duration::from_secs(1);
/// The servers' wishes are only heard within these limits.
const SHORTEST_PAUSE: Duration = Duration::from_millis(100);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// How many pages of a list of tools we read.
const MAX_PAGES: usize = 100;
/// How many tools with wishes for headers we remember.
const MAX_TOOLS: usize = 10_000;

pub type Stream = Events<BodyReader<'static>>;

/// What came back for a request.
pub struct Found {
    /// The answer, as one line for the agent.
    pub line: String,
    /// The stream it came in, because the server may not be done with it.
    pub rest: Option<Stream>,
    /// The session that the server has begun.
    session: Option<HeaderValue>,
}

/// What belongs to every message after `initialize`.
#[derive(Clone, Default)]
pub struct Session {
    /// Tells it apart from earlier ones.
    number: u64,
    /// The message that the agent has begun it with, and its id.
    hello: (Value, String),
    id: Option<HeaderValue>,
    version: Option<HeaderValue>,
}

impl Session {
    fn headers(&self) -> HeaderMap {
        let mut headers = basic_headers();
        for (name, value) in [(SESSION, &self.id), (PROTOCOL, &self.version)] {
            if let Some(value) = value {
                headers.insert(name, value.clone());
            }
        }
        headers
    }
}

fn basic_headers() -> HeaderMap {
    HeaderMap::from_iter([
        (
            ACCEPT,
            HeaderValue::from_static("application/json, text/event-stream"),
        ),
        (CONTENT_TYPE, HeaderValue::from_static("application/json")),
    ])
}

/// The version in the message itself, which only messages without a session have.
pub fn stateless_version<'a>(method: &str, params: &'a Map<String, Value>) -> Option<&'a str> {
    let version = params.get("_meta")?.get(VERSION)?.as_str()?;
    (method != INITIALIZE && !WITH_HANDSHAKE.contains(&version)).then_some(version)
}

/// How long to wait before the next try.
fn pause(wish: Option<Duration>) -> Duration {
    let pause = wish.unwrap_or(PAUSE);
    pause.clamp(SHORTEST_PAUSE, LONGEST_PAUSE)
}

impl Bridge {
    /// The headers for a message with this content.
    pub fn headers(&self, method: &str, params: &Map<String, Value>) -> HeaderMap {
        let Some(version) = stateless_version(method, params) else {
            return lock(&self.session).headers();
        };
        let mut headers = basic_headers();
        headers.insert(PROTOCOL, encode(version));
        headers.insert(METHOD, encode(method));
        let name = match method {
            "tools/call" | "prompts/get" => params.get("name"),
            "resources/read" => params.get("uri"),
            _ => None,
        };
        let Some(name) = name.and_then(Value::as_str) else {
            return headers;
        };
        headers.insert(NAME, encode(name));
        if let ("tools/call", Some(Value::Object(arguments))) = (method, params.get("arguments"))
            && let Some(wishes) = lock(&self.params).get(name)
        {
            add_params(&mut headers, wishes, arguments);
        }
        headers
    }

    /// Sends a message that gets no answer, so nobody could be told about a problem either.
    pub fn tell(&self, headers: &HeaderMap, text: &str) {
        let time = Some(TIME_TO_TELL);
        let answer = self
            .server
            .send(&self.side, "POST", headers, Some(text), time);
        // Only a connection that was read to its end can be used again.
        let _ = answer.and_then(|answer| read(answer, MAX_MESSAGE));
    }

    /// Tells the server that the session is over.
    pub fn leave(&self, time: Duration) {
        let session = lock(&self.session).clone();
        if session.id.is_some() {
            let headers = session.headers();
            // If that does not work, the server ends it by itself after a while.
            let _ = self
                .server
                .send(&self.side, "DELETE", &headers, None, Some(time));
        }
    }

    /// Gets the answer to a request.
    pub fn ask(
        self: &Arc<Self>,
        connection: &Agent,
        request: &Request,
        text: &str,
    ) -> Result<Found, Trouble> {
        if stateless_version(&request.method, &request.params).is_some() {
            return self.ask_stateless(connection, request, text);
        }
        if request.method == INITIALIZE {
            return self.begin_session(connection, &request.id, text);
        }
        let session = lock(&self.session).clone();
        let ask = |headers: &HeaderMap| self.post(connection, headers, &request.id, text, None);
        match ask(&session.headers()) {
            // The server does not know the session any more, for example after an update.
            Err(Trouble::Refused { status: 404, .. }) if session.id.is_some() => {
                self.renew(connection, &session)?;
                ask(&self.headers(&request.method, &request.params))
            }
            found => found,
        }
    }

    fn begin_session(&self, connection: &Agent, id: &Value, text: &str) -> Result<Found, Trouble> {
        let time = Some(TIME_TO_BEGIN);
        let mut found = self.post(connection, &basic_headers(), id, text, time)?;
        let answer = serde_json::from_str::<Value>(&found.line).unwrap_or_default();
        let version = answer.pointer("/result/protocolVersion");
        if let Some(version) = version.and_then(Value::as_str) {
            let mut session = lock(&self.session);
            *session = Session {
                number: session.number + 1,
                hello: (id.clone(), text.to_owned()),
                id: found.session.take(),
                version: Some(encode(version)),
            };
        }
        Ok(found)
    }

    /// Begins a new session in the same way in which the agent has begun the old one.
    fn renew(self: &Arc<Self>, connection: &Agent, old: &Session) -> Result<(), Trouble> {
        let _only_one = lock(&self.renewing);
        if lock(&self.session).number != old.number {
            return Ok(()); // Another request was faster.
        }
        let (id, text) = &old.hello;
        self.begin_session(connection, id, text)?;
        let session = lock(&self.session).clone();
        if session.number == old.number {
            return Err(Trouble::failed(
                "The server of this tool has ended the connection. It works again when the agent \
                 is started anew.",
            ));
        }
        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        self.tell(&session.headers(), &ready.to_string());
        self.listen();
        Ok(())
    }

    fn ask_stateless(
        &self,
        connection: &Agent,
        request: &Request,
        text: &str,
    ) -> Result<Found, Trouble> {
        let ask = |headers: &HeaderMap| self.post(connection, headers, &request.id, text, None);
        let headers = self.headers(&request.method, &request.params);
        let mut result = ask(&headers);
        let error = match &result {
            Err(Trouble::Refused { error, .. }) => {
                error.as_ref().and_then(|error| error.get("code"))
            }
            _ => None,
        };
        // An agent can know a tool from an earlier time, but then we don't know its wishes.
        if request.method == "tools/call"
            && error.is_some_and(|code| *code == WRONG_HEADERS)
            && self.learn_tools(connection, &request.params).is_ok()
        {
            let better = self.headers(&request.method, &request.params);
            if better != headers {
                result = ask(&better);
            }
        }
        let mut found = result?;
        if request.method == "tools/list" {
            found.line = self.check_tools(found.line);
        }
        Ok(found)
    }

    /// Reads the list of tools ourselves, for a call with these params.
    fn learn_tools(&self, connection: &Agent, call: &Map<String, Value>) -> Result<(), Trouble> {
        let mut meta = call.get("_meta").cloned().unwrap_or_default();
        if let Some(meta) = meta.as_object_mut() {
            // Everything else belongs to this one call.
            meta.retain(|name, _| name.starts_with("io.modelcontextprotocol/"));
        }
        let mut params = Map::from_iter([("_meta".to_owned(), meta)]);
        for page in 0..MAX_PAGES {
            let id = json!(format!("mytopus-{page}"));
            let headers = self.headers("tools/list", &params);
            let ask = json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params});
            let found = self.post(connection, &headers, &id, &ask.to_string(), None)?;
            let list = self.check_tools(found.line);
            let mut list = serde_json::from_str::<Value>(&list).unwrap_or_default();
            match list.pointer_mut("/result/nextCursor").map(Value::take) {
                Some(Value::String(next)) => params.insert("cursor".to_owned(), next.into()),
                _ => break,
            };
        }
        Ok(())
    }

    /// Remembers which arguments go into headers. Tools with a wish that is not allowed have to be
    /// left out of the list.
    fn check_tools(&self, line: String) -> String {
        let mut answer = serde_json::from_str::<Value>(&line).unwrap_or_default();
        let Some(Value::Array(tools)) = answer.pointer_mut("/result/tools") else {
            return line;
        };
        let before = tools.len();
        let mut known = lock(&self.params);
        tools.retain(|tool| {
            let Some(name) = tool.get("name").and_then(Value::as_str) else {
                return true;
            };
            known.remove(name);
            let wishes = params(tool.get("inputSchema").unwrap_or(&Value::Null));
            match wishes {
                Ok(wishes) if !wishes.is_empty() && known.len() < MAX_TOOLS => {
                    known.insert(name.to_owned(), wishes);
                }
                Ok(_) => {}
                Err(why) => {
                    // The other form of the name can't do any harm in a terminal.
                    eprintln!("The tool {name:?} is left out. It wants a header, but {why}.");
                    return false;
                }
            }
            true
        });
        if tools.len() == before {
            return line;
        }
        answer.to_string()
    }

    /// Sends a request and waits for its answer. What the server says before that goes to the
    /// agent right away.
    fn post(
        &self,
        connection: &Agent,
        headers: &HeaderMap,
        id: &Value,
        text: &str,
        time: Option<Duration>,
    ) -> Result<Found, Trouble> {
        let answer = self
            .server
            .send(connection, "POST", headers, Some(text), time)?;
        if !answer.status().is_success() {
            return Err(self.server.refused(answer));
        }
        let session = answer.headers().get(SESSION).cloned();
        let (line, rest) = match form(&answer) {
            Form::Json => {
                let line = self.sort(id, &read(answer, MAX_MESSAGE)?)?;
                (line.ok_or_else(not_understood)?, None)
            }
            Form::Stream => {
                let mut headers = headers.clone();
                if let Some(session) = &session {
                    headers.insert(SESSION, session.clone());
                }
                let events = Events::new(answer.into_body().into_reader(), MAX_MESSAGE);
                let (line, rest) = self.wait(connection, &headers, id, events)?;
                (line, Some(rest))
            }
            Form::Other => return Err(not_understood()),
        };
        Ok(Found {
            line,
            rest,
            session,
        })
    }

    /// Waits for the answer in a stream.
    fn wait(
        &self,
        connection: &Agent,
        headers: &HeaderMap,
        id: &Value,
        mut events: Stream,
    ) -> Result<(String, Stream), Trouble> {
        let mut last_sign = Instant::now();
        loop {
            match events.next() {
                Ok(Some(text)) => {
                    last_sign = Instant::now();
                    if let Some(line) = self.sort(id, text.as_bytes())? {
                        return Ok((line, events));
                    }
                }
                Err(error) if error.kind() == ErrorKind::FileTooLarge => return Err(too_big()),
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    return Err(not_understood());
                }
                // Servers may do this on purpose, so that a long wait needs no open connection.
                Ok(None) | Err(_) => {
                    if last_sign.elapsed() > LONGEST_SILENCE {
                        return Err(broke_off());
                    }
                    events = self.go_on(connection, headers, &events)?;
                }
            }
        }
    }

    /// Goes on with a stream that broke off. Only servers with sessions can do that.
    fn go_on(
        &self,
        connection: &Agent,
        headers: &HeaderMap,
        old: &Stream,
    ) -> Result<Stream, Trouble> {
        let can_go_on = old.last_id.is_some() && !headers.contains_key(METHOD);
        for _ in 0..if can_go_on { MAX_TRIES } else { 0 } {
            thread::sleep(pause(old.retry));
            match self.stream(connection, headers, old.last_id.as_deref()) {
                Ok(mut next) => {
                    next.retry = old.retry;
                    return Ok(next);
                }
                Err(Trouble::Refused {
                    status: 400..=499, ..
                }) => break,
                Err(_) => {}
            }
        }
        Err(broke_off())
    }

    /// Opens a stream in which only the server talks, from this event on.
    fn stream(
        &self,
        connection: &Agent,
        headers: &HeaderMap,
        last_id: Option<&str>,
    ) -> Result<Stream, Trouble> {
        let mut headers = headers.clone();
        headers.remove(CONTENT_TYPE);
        headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
        let event = last_id.and_then(|id| HeaderValue::from_bytes(id.as_bytes()).ok());
        if let Some(event) = event {
            headers.insert(LAST_EVENT, event);
        }
        let answer = self.server.send(connection, "GET", &headers, None, None)?;
        if !answer.status().is_success() {
            return Err(self.server.refused(answer));
        }
        if form(&answer) != Form::Stream {
            return Err(not_understood());
        }
        let mut events = Events::new(answer.into_body().into_reader(), MAX_MESSAGE);
        events.last_id = last_id.map(str::to_owned);
        Ok(events)
    }

    /// Some servers say something without being asked. This opens the stream for it.
    pub fn listen(self: &Arc<Self>) {
        let session = lock(&self.session).clone();
        if session.id.is_none() {
            return;
        }
        let connection = self.server.connection();
        let old = lock(&self.listener).replace(connection.clone());
        if let Some(old) = old {
            old.shutdown();
        }
        let bridge = Arc::clone(self);
        let work = move || bridge.hear(&connection, &session.headers());
        // Without this thread, only these extra messages are missing.
        let _ = thread::Builder::new().spawn(work);
    }

    fn hear(&self, connection: &Agent, headers: &HeaderMap) {
        let (mut last_id, mut retry, mut silent) = (None, None, 0);
        while silent < MAX_SILENT {
            let begin = Instant::now();
            silent += 1;
            match self.stream(connection, headers, last_id.as_deref()) {
                Ok(mut events) => {
                    while let Ok(Some(text)) = events.next() {
                        silent = 0;
                        // Answers do not belong here, so nobody waits for one.
                        let _ = self.sort(&Value::Null, text.as_bytes());
                    }
                    (last_id, retry) = (events.last_id, events.retry.or(retry));
                    if begin.elapsed() > GOOD_STREAM {
                        silent = 0;
                    }
                }
                // Most servers have nothing to say.
                Err(Trouble::Refused {
                    status: 400..=499, ..
                }) => return,
                Err(_) => {}
            }
            thread::sleep(pause(retry));
        }
    }

    /// Takes apart what the server says. The answer to our request comes back, and everything else
    /// goes to the agent. Nothing else that the server says gets there.
    fn sort(&self, id: &Value, text: &[u8]) -> Result<Option<String>, Trouble> {
        let mut message = parse(text).map_err(|why| match why.code {
            BROKEN => not_understood(),
            _ => too_big(),
        })?;
        let had_login = self.server.hide_logins(&mut message);
        let Value::Array(messages) = message else {
            let line = match had_login {
                true => message.to_string(),
                // Line breaks can only be between the parts of the message, so they mean nothing.
                false => String::from_utf8_lossy(text).replace(['\r', '\n'], " "),
            };
            return Ok(self.sort_one(id, message, line));
        };
        // Some older servers put several messages into one text.
        let mut answer = None;
        for message in messages {
            let line = message.to_string();
            answer = answer.or(self.sort_one(id, message, line));
        }
        Ok(answer)
    }

    fn sort_one(&self, id: &Value, mut message: Value, line: String) -> Option<String> {
        if message.get("method").is_some() {
            self.write(&line);
            return None;
        }
        message.get("result").or_else(|| message.get("error"))?;
        if message.get("id") == Some(id) {
            return Some(line);
        }
        // It can't be for anybody else, so the server only wrote the id in another way.
        message["id"] = id.clone();
        Some(message.to_string())
    }
}
