//! The screens of the app as a web page that only this computer can reach.
//!
//! This is a very small web server on purpose. It knows the built-in files and the requests of the
//! screens, answers one request per connection, and has a limit for everything.
//!
//! Other people can have an account on the same computer. They can't read what is sent here, but
//! they can connect to this server, and listen at its address after it has ended. That is why:
//!
//! - The address is new with each start: a random `127.x.y.z`, or a random name below `localhost`.
//!   So no browser has anything from there yet, like a script that it kept or a service worker.
//! - The part of the address after `#`, which browsers never send, has a code. It works once, and
//!   only for two minutes. The page and the program each make the same key out of it.
//! - Every request and every answer proves that its sender knows this key, see [`prove`]. The code
//!   and the key are never sent. The other side of this is `ui/app/bridge.js`.
//! - Requests of other web pages are refused, also if their name points to this computer.
//! - Nobody can keep the browser of the person out with many connections that say nothing.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hmac::{Hmac, KeyInit, Mac};
use mytopus_app::{ApiError, App, Code};
use mytopus_core::ids::{hex, random_bytes};
use serde_json::Value;
use sha2::{Digest, Sha256};

static PAGES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/pages.rs"));

const MAX_HEAD: usize = 16 << 10;
/// Enough for the biggest skill, also when many of its signs need two bytes in JSON.
const MAX_BODY: usize = 48 << 20;
const MAX_VISITORS: usize = 64;
const TIME_FOR_CODE: Duration = Duration::from_secs(120);
const TIME_FOR_HEAD: Duration = Duration::from_secs(5);
const TIME_FOR_BODY: Duration = Duration::from_secs(60);
const A_MOMENT: Duration = Duration::from_millis(2);

const SAFE: &str = "\
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; \
img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'\r\n\
X-Content-Type-Options: nosniff\r\n\
X-Frame-Options: DENY\r\n\
Referrer-Policy: no-referrer\r\n\
Cross-Origin-Opener-Policy: same-origin\r\n\
Cross-Origin-Resource-Policy: same-origin\r\n\
Cache-Control: no-store\r\n\
Connection: close\r\n";

/// Where the browser is that shall show the page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Here,
    /// At the other end of a tunnel, for example of SSH. It only reaches names below `localhost`.
    Elsewhere,
}

pub struct Page {
    app: App,
    host: String,
    pub port: u16,
    listeners: Vec<TcpListener>,
    /// Of the newest address, until somebody used it.
    code: Mutex<Option<OneTime>>,
    /// One for each page that was opened with such a code.
    keys: Mutex<Vec<String>>,
    /// Who is connected right now, the oldest first.
    visitors: Mutex<VecDeque<Arc<Visitor>>>,
}

struct OneTime {
    code: String,
    until: Instant,
}

/// One connection. Its thread never waits for longer than a moment, so that it can end at any time.
struct Visitor {
    stream: TcpStream,
    /// It has proven that it is a page of the person.
    is_known: AtomicBool,
    /// Somebody else needs its place.
    must_go: AtomicBool,
}

struct Head {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
}

/// Who asks, and how the answer has to be proven.
struct Asker<'a> {
    secret: String,
    /// Random and different with each request, so that nobody can use an old answer again.
    value: &'a str,
}

struct Reply {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
    /// Only for somebody who has proven to know the secret.
    proof: Option<String>,
}

/// Only a number. For everybody who has no business here, and for a page that only wants the proof.
fn only(status: u16) -> Reply {
    Reply {
        status,
        kind: "text/plain",
        body: Vec::new(),
        proof: None,
    }
}

/// What only somebody who knows the secret can say about these lines.
fn prove(secret: &str, lines: &[&str]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any length is fine");
    mac.update(lines.join("\n").as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// The key of a page, from the code in its address and the random value that it sent with it. Later,
/// the code alone is worth nothing, for example in the history of the browser.
fn key_from(code: &str, value: &str) -> String {
    prove(code, &["key", value])
}

fn digest(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// Compare without telling through the time how much of it was right.
fn same(a: &str, b: &str) -> bool {
    let differences = a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b));
    a.len() == b.len() && differences == 0
}

fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Listen where nobody was before, as far as anybody can guess.
fn listen(browser: Browser) -> io::Result<(String, Vec<TcpListener>)> {
    // Windows and Linux have 16 million addresses for themselves.
    if browser == Browser::Here {
        let [a, b, c] = random_bytes::<3>().map(|n| n.clamp(1, 254));
        let address = Ipv4Addr::new(127, a, b, c);
        if let Ok(listener) = TcpListener::bind((address, 0)) {
            return Ok((address.to_string(), vec![listener]));
        }
    }
    // A Mac has only one. But browsers know that all names below `localhost` are this computer.
    let name = format!("{}.localhost", hex(&random_bytes::<6>()));
    for _ in 0..100 {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = first.local_addr()?.port();
        // Such a name also stands for a second address, so nobody else must listen there.
        match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
            Ok(second) => return Ok((name, vec![first, second])),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {}
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {}
            // This computer does not have it.
            Err(_) => return Ok((name, vec![first])),
        }
    }
    Err(ErrorKind::AddrInUse.into())
}

impl Head {
    /// The first line and the headers. `None` if it is not a normal request.
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, target, version) = (first.next()?, first.next()?, first.next()?);
        if first.next().is_some() || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
            return None;
        }
        let headers = lines.map(|line| {
            let (name, value) = line.split_once(':')?;
            let is_name = |c: u8| c.is_ascii_alphanumeric() || b"-_".contains(&c);
            let is_fine = !name.is_empty() && name.bytes().all(is_name);
            is_fine.then(|| (name.to_ascii_lowercase(), value.trim().to_owned()))
        });
        Some(Self {
            method: method.into(),
            target: target.into(),
            headers: headers.collect::<Option<_>>()?,
        })
    }

    /// The value of a header. Fails if it is there more than once.
    fn header(&self, name: &str) -> Result<Option<&str>, u16> {
        let mut found = self.headers.iter().filter(|(n, _)| n == name);
        let first = found.next().map(|(_, value)| value.as_str());
        if found.next().is_some() {
            return Err(400);
        }
        Ok(first)
    }
}

fn kind_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, end)| end) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

/// One of the files of the screens.
fn file(target: &str) -> Reply {
    let path = target.split('?').next().unwrap_or_default();
    let path = if path == "/" { "/index.html" } else { path };
    let found = PAGES.iter().find(|(name, _)| *name == path);
    found.map_or_else(
        || only(404),
        |(name, data)| Reply {
            status: 200,
            kind: kind_of(name),
            body: data.to_vec(),
            proof: None,
        },
    )
}

fn answer(result: Result<Value, ApiError>) -> Reply {
    let (status, body) = match result {
        Ok(value) => (200, value.to_string()),
        Err(problem) => {
            let status = match problem.code {
                Code::Internal => 500,
                _ => 400,
            };
            (status, serde_json::to_string(&problem).unwrap_or_default())
        }
    };
    Reply {
        status,
        kind: "application/json",
        body: body.into_bytes(),
        proof: None,
    }
}

impl Visitor {
    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            is_known: AtomicBool::new(false),
            must_go: AtomicBool::new(false),
        })
    }

    /// Read and write, but not for longer than this.
    fn within(&self, time: Duration) -> Limited<'_> {
        Limited {
            visitor: self,
            until: Instant::now() + time,
        }
    }
}

struct Limited<'a> {
    visitor: &'a Visitor,
    until: Instant,
}

impl Limited<'_> {
    /// On Windows, nobody can wake up a thread that waits for a connection. So this one only naps.
    fn patiently<T>(&self, mut attempt: impl FnMut(&TcpStream) -> io::Result<T>) -> io::Result<T> {
        while Instant::now() < self.until && !self.visitor.must_go.load(Ordering::SeqCst) {
            match attempt(&self.visitor.stream) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => thread::sleep(A_MOMENT),
                done => return done,
            }
        }
        Err(ErrorKind::TimedOut.into())
    }
}

impl Read for Limited<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.patiently(|mut stream| stream.read(buffer))
    }
}

impl Write for Limited<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.patiently(|mut stream| stream.write(data))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Read until the empty line. Returns also what already came of the body.
fn read_head(visitor: &Visitor) -> Result<(Head, Vec<u8>), u16> {
    let mut from = visitor.within(TIME_FOR_HEAD);
    let mut data = Vec::new();
    let mut part = [0; 4096];
    loop {
        let count = from.read(&mut part).map_err(|_| 408_u16)?;
        if count == 0 {
            return Err(400);
        }
        // The end can be split between two parts.
        let before = data.len().saturating_sub(3);
        data.extend_from_slice(&part[..count]);
        if let Some(at) = data[before..].windows(4).position(|w| w == b"\r\n\r\n") {
            let body = data.split_off(before + at + 4);
            data.truncate(before + at);
            let head = String::from_utf8(data).ok();
            let head = head.and_then(|text| Head::parse(&text)).ok_or(400_u16)?;
            return Ok((head, body));
        }
        if data.len() > MAX_HEAD {
            return Err(431);
        }
    }
}

fn read_body(visitor: &Visitor, head: &Head, mut body: Vec<u8>) -> Result<Vec<u8>, u16> {
    let length = match (
        head.header("transfer-encoding")?,
        head.header("content-length")?,
    ) {
        (None, Some(length)) if length.bytes().all(|b| b.is_ascii_digit()) => {
            length.parse::<usize>().map_err(|_| 413_u16)?
        }
        _ => return Err(411),
    };
    if length > MAX_BODY {
        return Err(413);
    }
    if body.len() < length {
        let missing = (length - body.len()) as u64;
        let from = visitor.within(TIME_FOR_BODY);
        from.take(missing)
            .read_to_end(&mut body)
            .map_err(|_| 408_u16)?;
    }
    // The request was proven with this digest, before anything of the body was read.
    let is_right = head.header("x-mytopus-body")? == Some(digest(&body).as_str());
    if body.len() != length || !is_right {
        return Err(400);
    }
    Ok(body)
}

impl Page {
    pub fn open(app: App, browser: Browser) -> io::Result<Self> {
        let (host, listeners) = listen(browser)?;
        Ok(Self {
            app,
            host,
            port: listeners[0].local_addr()?.port(),
            listeners,
            code: Mutex::default(),
            keys: Mutex::default(),
            visitors: Mutex::default(),
        })
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    /// What the person opens. Whoever is first can do everything that the person can. The address
    /// before this one does not work any more.
    pub fn address(&self) -> String {
        let code = hex(&random_bytes::<16>());
        let address = format!("http://{}:{}/#code={code}", self.host, self.port);
        let until = Instant::now() + TIME_FOR_CODE;
        *hold(&self.code) = Some(OneTime { code, until });
        address
    }

    /// Whether nobody has used the newest address yet, and it still works.
    pub fn is_waiting(&self) -> bool {
        let code = hold(&self.code);
        code.as_ref().is_some_and(|one| Instant::now() < one.until)
    }

    /// Answer requests until the program ends.
    pub fn serve(self: &Arc<Self>) {
        thread::scope(|scope| {
            for listener in &self.listeners {
                scope.spawn(move || self.listen(listener));
            }
        });
    }

    fn listen(self: &Arc<Self>, listener: &TcpListener) {
        for stream in listener.incoming() {
            match stream.and_then(Visitor::new) {
                Ok(visitor) => self.let_in(Arc::new(visitor)),
                // For example too many open files. Trying again at once would only burn time.
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn let_in(self: &Arc<Self>, visitor: Arc<Visitor>) {
        let mut visitors = hold(&self.visitors);
        if visitors.len() >= MAX_VISITORS {
            // Somebody else can open many connections and say nothing. The oldest of them has to
            // go, and the browser of the person gets its place, because it asks at once.
            let is_stranger = |v: &Arc<Visitor>| !v.is_known.load(Ordering::SeqCst);
            let Some(oldest) = visitors.iter().position(is_stranger) else {
                return;
            };
            if let Some(oldest) = visitors.remove(oldest) {
                oldest.must_go.store(true, Ordering::SeqCst);
            }
        }
        visitors.push_back(visitor.clone());
        drop(visitors);
        let page = self.clone();
        thread::spawn(move || {
            page.handle(&visitor);
            hold(&page.visitors).retain(|other| !Arc::ptr_eq(other, &visitor));
        });
    }

    fn handle(&self, visitor: &Visitor) {
        let reply = match read_head(visitor) {
            Ok((head, body)) => self.reply(visitor, &head, body),
            Err(status) => only(status),
        };
        let proof = reply
            .proof
            .map(|proof| format!("X-Mytopus-Proof: {proof}\r\n"));
        let head = format!(
            "HTTP/1.1 {} -\r\n{SAFE}{}Content-Type: {}\r\nContent-Length: {}\r\n\r\n",
            reply.status,
            proof.unwrap_or_default(),
            reply.kind,
            reply.body.len()
        );
        let mut to = visitor.within(TIME_FOR_BODY);
        let sent = to
            .write_all(head.as_bytes())
            .and_then(|()| to.write_all(&reply.body));
        if sent.is_ok() && visitor.stream.shutdown(Shutdown::Write).is_ok() {
            // Closing with unread data could throw the answer away before the browser has it.
            let rest = visitor.within(Duration::from_secs(1));
            let _ = io::copy(&mut rest.take(1 << 20), &mut io::sink());
        }
    }

    fn reply(&self, visitor: &Visitor, head: &Head, body: Vec<u8>) -> Reply {
        let asker = match self.check(head) {
            Ok(Some(asker)) => asker,
            Ok(None) => return file(&head.target),
            Err(status) => return only(status),
        };
        visitor.is_known.store(true, Ordering::SeqCst);
        let mut reply = match read_body(visitor, head, body) {
            Ok(body) => self.answer(&head.target, &body),
            Err(status) => only(status),
        };
        let status = reply.status.to_string();
        let lines = ["answer", asker.value, &status, &digest(&reply.body)];
        reply.proof = Some(prove(&asker.secret, &lines));
        reply
    }

    /// Whether a request comes from our own page. `None` if it only wants a file, which everybody
    /// may have.
    fn check<'a>(&self, head: &'a Head) -> Result<Option<Asker<'a>>, u16> {
        let host = head.header("host")?.ok_or(400_u16)?;
        // A foreign web page can give its own name the address of this computer. The port can be
        // different, because a tunnel can have another one at its other end.
        let name = match host.rsplit_once(':') {
            Some((name, port)) if port.parse::<u16>().is_ok() => name,
            _ => host,
        };
        if name != self.host {
            return Err(403);
        }
        match head.method.as_str() {
            "GET" => return Ok(None),
            "POST" => {}
            _ => return Err(405),
        }
        let is_foreign = |origin| origin != format!("http://{host}");
        if head.header("origin")?.is_some_and(is_foreign)
            || (head.header("sec-fetch-site")?).is_some_and(|site| site != "same-origin")
        {
            return Err(403);
        }
        if head.header("content-type")? != Some("application/json") {
            return Err(415);
        }
        self.asker(head)?.ok_or(401).map(Some)
    }

    /// Who has proven this request. The digest of its body is part of the proof, so that nobody
    /// else can make this program read a big one.
    fn asker<'a>(&self, head: &'a Head) -> Result<Option<Asker<'a>>, u16> {
        let (Some(value), Some(body), Some(proof)) = (
            head.header("x-mytopus-value")?,
            head.header("x-mytopus-body")?,
            head.header("x-mytopus-proof")?,
        ) else {
            return Ok(None);
        };
        let lines = ["request", value, &head.target, body];
        let is_from = |secret: &str| same(proof, &prove(secret, &lines));
        if head.target != "/key" {
            let keys = hold(&self.keys);
            let secret = keys.iter().find(|key| is_from(key)).cloned();
            return Ok(secret.map(|secret| Asker { secret, value }));
        }
        // A wrong try does not use up the code, or anybody could keep the person out.
        let is_right = |one: &mut OneTime| Instant::now() < one.until && is_from(&one.code);
        let used = hold(&self.code).take_if(is_right);
        Ok(used.map(|one| {
            hold(&self.keys).push(key_from(&one.code, value));
            let secret = one.code;
            Asker { secret, value }
        }))
    }

    fn answer(&self, target: &str, body: &[u8]) -> Reply {
        // The proof of the answer is all that the page wants to know.
        if matches!(target, "/key" | "/hello") {
            return only(200);
        }
        let Some(method) = target.strip_prefix("/api/") else {
            return only(404);
        };
        let Ok(params) = serde_json::from_slice(body) else {
            let message = "Mytopus did not understand this request.";
            return answer(Err(ApiError::new(Code::Invalid, message)));
        };
        let work = AssertUnwindSafe(|| self.app.call(method, params));
        let broken = |_| Err(ApiError::new(Code::Internal, "Something went wrong."));
        answer(catch_unwind(work).unwrap_or_else(broken))
    }
}

// The example `try_the_screens` uses this file too, and there the path would be another one.
#[cfg(test)]
#[path = "page/tests.rs"]
mod tests;
