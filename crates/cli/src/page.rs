//! The screens of the app as a web page that only this computer can reach.
//!
//! This is a very small web server on purpose. It knows the built-in files and the requests of the
//! screens, answers one request per connection, and has a limit for everything. What protects it:
//!
//! - It listens only on this computer, at an address that changes with each start.
//! - Every request needs a password that is made at the start and is only in the address that the
//!   person opens. It is in the part after `#`, which browsers never send anywhere.
//! - Requests of other web pages are refused, also when their name points to this computer.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mytopus_app::{ApiError, App, Code};
use mytopus_core::ids::{hex, random_bytes};
use serde_json::Value;

static PAGES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/pages.rs"));

const MAX_HEAD: usize = 16 << 10;
/// Enough for the biggest skill, also when many of its signs need two bytes in JSON.
const MAX_BODY: usize = 48 << 20;
const MAX_CONNECTIONS: usize = 64;
const TIME_FOR_HEAD: Duration = Duration::from_secs(10);
const TIME_FOR_BODY: Duration = Duration::from_secs(60);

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

pub struct Page {
    app: App,
    password: String,
    connections: AtomicUsize,
}

struct Head {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
}

struct Reply {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
}

/// Only a number, for everybody who has no business here.
fn refuse(status: u16) -> Reply {
    Reply {
        status,
        kind: "text/plain",
        body: Vec::new(),
    }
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

    /// The value of a header. `Err` if it is there more than once.
    fn header(&self, name: &str) -> Result<Option<&str>, ()> {
        let mut found = self.headers.iter().filter(|(n, _)| n == name);
        let first = found.next().map(|(_, value)| value.as_str());
        if found.next().is_some() {
            return Err(());
        }
        Ok(first)
    }
}

fn is_this_computer(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    matches!(name, "127.0.0.1" | "localhost")
}

/// Compare without telling through the time how much of it was right.
fn same(a: &str, b: &str) -> bool {
    let differences = a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b));
    a.len() == b.len() && differences == 0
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
    }
}

/// Reads from a connection, but not for longer than until a certain moment.
struct Limited<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl Read for Limited<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buffer)
    }
}

/// Read until the empty line. Returns also what already came of the body.
fn read_head(stream: &TcpStream) -> Result<(Head, Vec<u8>), u16> {
    let mut from = Limited {
        stream,
        until: Instant::now() + TIME_FOR_HEAD,
    };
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

impl Page {
    pub fn new(app: App) -> Self {
        Self {
            app,
            password: hex(&random_bytes::<32>()),
            connections: AtomicUsize::new(0),
        }
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    /// What the person opens. Whoever has it can do everything that the person can.
    pub fn address(&self, port: u16) -> String {
        format!("http://127.0.0.1:{port}/#token={}", self.password)
    }

    /// Answer requests until the program ends.
    pub fn serve(self: &Arc<Self>, listener: &TcpListener) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // For example too many open files. Trying again at once would only burn time.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if self.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                self.connections.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let page = self.clone();
            std::thread::spawn(move || {
                page.handle(&stream);
                page.connections.fetch_sub(1, Ordering::SeqCst);
            });
        }
    }

    fn handle(&self, stream: &TcpStream) {
        let reply = match read_head(stream) {
            Ok((head, body)) => {
                let work = AssertUnwindSafe(|| self.reply(stream, &head, body));
                catch_unwind(work).unwrap_or_else(|_| {
                    answer(Err(ApiError::new(Code::Internal, "Something went wrong.")))
                })
            }
            Err(status) => refuse(status),
        };
        let head = format!(
            "HTTP/1.1 {} -\r\n{SAFE}Content-Type: {}\r\nContent-Length: {}\r\n\r\n",
            reply.status,
            reply.kind,
            reply.body.len()
        );
        let _ = stream.set_write_timeout(Some(TIME_FOR_BODY));
        let mut to = stream;
        let sent = to
            .write_all(head.as_bytes())
            .and_then(|()| to.write_all(&reply.body));
        if sent.is_ok() && stream.shutdown(std::net::Shutdown::Write).is_ok() {
            // Closing with unread data could throw the answer away before the browser has it.
            let mut rest = Limited {
                stream,
                until: Instant::now() + Duration::from_secs(1),
            };
            let _ = io::copy(&mut rest.by_ref().take(1 << 20), &mut io::sink());
        }
    }

    fn reply(&self, stream: &TcpStream, head: &Head, body: Vec<u8>) -> Reply {
        let Ok(Some(host)) = head.header("host") else {
            return refuse(400);
        };
        // A foreign web page can give its own name the address of this computer.
        if !is_this_computer(host) {
            return refuse(403);
        }
        if head.method == "GET" {
            let path = head.target.split('?').next().unwrap_or_default();
            let path = if path == "/" { "/index.html" } else { path };
            let found = PAGES.iter().find(|(name, _)| *name == path);
            return found.map_or_else(
                || refuse(404),
                |(name, data)| Reply {
                    status: 200,
                    kind: kind_of(name),
                    body: data.to_vec(),
                },
            );
        }
        let method = head.target.strip_prefix("/api/");
        let Some(method) = method.filter(|_| head.method == "POST") else {
            return refuse(405);
        };
        if let Err(status) = self.check(head, host) {
            return refuse(status);
        }
        match read_body(stream, head, body) {
            Ok(body) => match serde_json::from_slice(&body) {
                Ok(params) => answer(self.app.call(method, params)),
                Err(_) => answer(Err(ApiError::new(
                    Code::Invalid,
                    "Mytopus did not understand this request.",
                ))),
            },
            Err(status) => refuse(status),
        }
    }

    /// Whether a request comes from our own page.
    fn check(&self, head: &Head, host: &str) -> Result<(), u16> {
        let header = |name| head.header(name).map_err(|()| 400_u16);
        if header("origin")?.is_some_and(|origin| origin != format!("http://{host}"))
            || header("sec-fetch-site")?.is_some_and(|site| site != "same-origin")
        {
            return Err(403);
        }
        if !header("x-mytopus-token")?.is_some_and(|given| same(given, &self.password)) {
            return Err(401);
        }
        if !header("content-type")?.is_some_and(|kind| kind.starts_with("application/json")) {
            return Err(415);
        }
        Ok(())
    }
}

fn read_body(stream: &TcpStream, head: &Head, mut body: Vec<u8>) -> Result<Vec<u8>, u16> {
    let length = match (
        head.header("transfer-encoding"),
        head.header("content-length"),
    ) {
        (Ok(None), Ok(Some(length))) if length.bytes().all(|b| b.is_ascii_digit()) => {
            length.parse::<usize>().map_err(|_| 413_u16)?
        }
        _ => return Err(411),
    };
    if length > MAX_BODY {
        return Err(413);
    }
    if body.len() < length {
        let from = Limited {
            stream,
            until: Instant::now() + TIME_FOR_BODY,
        };
        let missing = (length - body.len()) as u64;
        from.take(missing)
            .read_to_end(&mut body)
            .map_err(|_| 408_u16)?;
    }
    if body.len() != length {
        return Err(400);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use mytopus_agents::Machine;
    use mytopus_app::Places;
    use serde_json::json;

    use super::*;

    struct Running {
        page: Arc<Page>,
        port: u16,
        _dir: tempfile::TempDir,
    }

    fn places(dir: &Path) -> Places {
        fs::create_dir(dir.join("home")).unwrap();
        // Never touch the real keychain.
        fs::write(dir.join("home/keychain"), "file\n").unwrap();
        fs::write(dir.join("program"), "").unwrap();
        let mut machine = Machine::this_computer().unwrap();
        machine.home = dir.join("user");
        machine.vars.clear();
        fs::create_dir(&machine.home).unwrap();
        Places {
            home: dir.join("home"),
            brain: dir.join("user/Mytopus"),
            program: dir.join("program"),
            machine,
        }
    }

    fn start() -> Running {
        let dir = tempfile::tempdir().unwrap();
        let page = Arc::new(Page::new(App::new(places(dir.path()))));
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = page.clone();
        std::thread::spawn(move || server.serve(&listener));
        Running {
            page,
            port,
            _dir: dir,
        }
    }

    impl Running {
        /// Send exactly this and read the whole answer.
        fn raw(&self, request: &[u8]) -> (u16, String) {
            let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            let _ = stream.write_all(request);
            let mut answer = Vec::new();
            let _ = stream.read_to_end(&mut answer);
            let answer = String::from_utf8_lossy(&answer).into_owned();
            let status = answer.split(' ').nth(1).and_then(|s| s.parse().ok());
            (status.unwrap_or(0), answer)
        }

        /// A request of the screens, with some headers replaced or, with "", left out.
        fn ask(&self, method: &str, body: &str, other: &[(&str, &str)]) -> (u16, String) {
            let host = format!("127.0.0.1:{}", self.port);
            let origin = format!("http://{host}");
            let length = body.len().to_string();
            let mut headers = vec![
                ("Host", host.as_str()),
                ("Origin", &origin),
                ("Sec-Fetch-Site", "same-origin"),
                ("Content-Type", "application/json"),
                ("X-Mytopus-Token", &self.page.password),
                ("Content-Length", &length),
            ];
            for (name, value) in other {
                headers.retain(|(n, _)| n != name);
                if !value.is_empty() {
                    headers.push((name, value));
                }
            }
            let mut text = format!("POST /api/{method} HTTP/1.1\r\n");
            for (name, value) in headers {
                text.push_str(&format!("{name}: {value}\r\n"));
            }
            self.raw(format!("{text}\r\n{body}").as_bytes())
        }

        fn get(&self, path: &str) -> (u16, String) {
            let host = format!("Host: localhost:{}", self.port);
            self.raw(format!("GET {path} HTTP/1.1\r\n{host}\r\n\r\n").as_bytes())
        }

        fn wait_for_connections(&self, count: usize) {
            let end = Instant::now() + Duration::from_secs(8);
            while self.page.connections.load(Ordering::SeqCst) != count {
                assert!(Instant::now() < end, "there are never {count} connections");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn body(answer: &str) -> Value {
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    #[test]
    fn the_screens_can_ask() {
        let server = start();
        let (status, answer) = server.ask("state", "{}", &[]);
        assert_eq!(
            (status, body(&answer)["phase"].as_str()),
            (200, Some("new"))
        );
        let (status, answer) = server.ask("items.list", "{}", &[]);
        assert_eq!(
            (status, body(&answer)["code"].as_str()),
            (400, Some("not_ready"))
        );
        let name = json!({"computer_name": "Desk ö"}).to_string();
        assert_eq!(server.ask("setup.create", &name, &[]).0, 200);
        let state = body(&server.ask("state", "{}", &[]).1);
        assert_eq!(state["computer"]["name"], "Desk ö");
        // A body that needs many parts.
        let text = "ö".repeat(90_000);
        let fact = json!({"kind": "fact", "area": "personal", "title": "Long", "text": text});
        let (status, answer) = server.ask("items.save", &fact.to_string(), &[]);
        assert_eq!(status, 200, "{answer}");
        for broken in ["", "{", "[1", "\u{0}"] {
            let (status, answer) = server.ask("state", broken, &[]);
            assert_eq!(
                (status, body(&answer)["code"].as_str()),
                (400, Some("invalid"))
            );
        }
        // Through SSH the page has another port and maybe another name.
        let elsewhere = [
            ("Host", "localhost:9000"),
            ("Origin", "http://localhost:9000"),
        ];
        assert_eq!(server.ask("state", "{}", &elsewhere).0, 200);
        assert_eq!(
            server
                .ask("state", "{}", &[("Origin", ""), ("Sec-Fetch-Site", "")])
                .0,
            200
        );
    }

    #[test]
    fn nobody_else_can_ask() {
        let server = start();
        let password = server.page.password.clone();
        assert_eq!(password.len(), 64);
        let nearly = format!("{}x", &password[..63]);
        let refused: &[(u16, &[(&str, &str)])] = &[
            (401, &[("X-Mytopus-Token", "")]),
            (401, &[("X-Mytopus-Token", &nearly)]),
            (401, &[("X-Mytopus-Token", &password[..63])]),
            // A page of somebody else in the same browser.
            (403, &[("Origin", "https://example.com")]),
            (403, &[("Origin", "null")]),
            (403, &[("Origin", "http://localhost:3000")]),
            (403, &[("Sec-Fetch-Site", "cross-site")]),
            (403, &[("Sec-Fetch-Site", "same-site")]),
            // A name of somebody else that points to this computer.
            (
                403,
                &[("Host", "example.com"), ("Origin", "http://example.com")],
            ),
            (403, &[("Host", "127.0.0.1.example.com")]),
            (403, &[("Host", "localhost:80@example.com")]),
            (400, &[("Host", "")]),
            (415, &[("Content-Type", "text/plain")]),
            (411, &[("Content-Length", "")]),
            (411, &[("Content-Length", "-1")]),
            (411, &[("Transfer-Encoding", "chunked")]),
            (413, &[("Content-Length", "99999999999")]),
            (413, &[("Content-Length", "99999999999999999999999999")]),
        ];
        for (expected, headers) in refused {
            let (status, answer) = server.ask("state", "{}", headers);
            assert_eq!(status, *expected, "{headers:?}");
            assert!(answer.ends_with("Content-Length: 0\r\n\r\n"), "{answer}");
        }
        let twice = format!(
            "POST /api/state HTTP/1.1\r\nHost: localhost\r\nX-Mytopus-Token: x\r\nX-Mytopus-Token: {password}\r\n\
             Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        assert_eq!(server.raw(twice.as_bytes()).0, 400);
        assert!(!server.get("/").1.contains(&password));
    }

    #[test]
    fn files_of_the_screens() {
        let server = start();
        let (status, answer) = server.get("/");
        assert_eq!(status, 200);
        assert!(answer.contains("Content-Type: text/html; charset=utf-8\r\n"));
        assert!(answer.contains("default-src 'none'") && answer.contains("<div id=\"app\">"));
        let (status, answer) = server.get("/main.js?x=1");
        assert_eq!(status, 200);
        assert!(answer.contains("Content-Type: text/javascript"));
        for path in [
            "/../Cargo.toml",
            "/%2e%2e/x",
            "//main.js",
            "/main.js/",
            "/api/state",
            "x",
            "/\u{0}",
        ] {
            assert_eq!(server.get(path).0, 404, "{path}");
        }
        for (_, data) in PAGES {
            assert!(!data.is_empty());
        }
        // Everything that the page wants must have the right type, or the browser refuses it.
        let unknown = PAGES
            .iter()
            .find(|(name, _)| kind_of(name).ends_with("octet-stream"));
        assert_eq!(unknown.map(|(name, _)| name), None);
    }

    #[test]
    fn strange_requests_do_not_hurt() {
        let server = start();
        let long = format!(
            "GET / HTTP/1.1\r\nHost: localhost\r\nX: {}\r\n\r\n",
            "x".repeat(40_000)
        );
        for (expected, request) in [
            (431, long.as_bytes()),
            (400, b"\r\n\r\n".as_slice()),
            (400, b"GET /\r\n\r\n"),
            (400, b"GET / HTTP/2\r\n\r\n"),
            (400, b"GET / HTTP/1.1\r\nHost localhost\r\n\r\n"),
            (
                400,
                b"GET / HTTP/1.1\r\nHost: localhost\r\n folded: x\r\n\r\n",
            ),
            (400, b"\xff\xfe\x00 / HTTP/1.1\r\n\r\n"),
            (
                405,
                b"OPTIONS /api/state HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
            (405, b"POST / HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            (
                405,
                b"DELETE /api/state HTTP/1.1\r\nHost: localhost\r\n\r\n",
            ),
        ] {
            let text = String::from_utf8_lossy(&request[..request.len().min(60)]).into_owned();
            assert_eq!(server.raw(request).0, expected, "{text}");
        }
        // Many connections that say nothing: new ones are closed, and later everything works again.
        server.wait_for_connections(0);
        let connect = || TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        let silent: Vec<_> = (0..MAX_CONNECTIONS + 20).map(|_| connect()).collect();
        server.wait_for_connections(MAX_CONNECTIONS);
        assert_eq!(server.get("/").0, 0);
        drop(silent);
        server.wait_for_connections(0);
        assert_eq!(server.get("/").0, 200);
        assert_eq!(server.ask("state", "{}", &[]).0, 200);
    }
}
