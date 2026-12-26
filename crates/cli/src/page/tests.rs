use std::fs;
use std::net::SocketAddr;
use std::path::Path;

use mytopus_agents::Machine;
use mytopus_app::Places;
use serde_json::json;

use super::*;

/// The server, and a page that was opened with its address.
struct Running {
    page: Arc<Page>,
    key: String,
    _dir: tempfile::TempDir,
}

#[derive(Debug)]
struct Answer {
    status: u16,
    head: String,
    body: String,
    is_proven: bool,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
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

fn start(browser: Browser) -> Running {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(places(dir.path()));
    let page = Arc::new(Page::open(app, browser).unwrap());
    let server = page.clone();
    thread::spawn(move || server.serve());
    let mut running = Running {
        page,
        key: String::new(),
        _dir: dir,
    };
    running.key = running.trade(&running.code()).expect("the code is new");
    running
}

impl Running {
    /// The code in a new address.
    fn code(&self) -> String {
        let address = self.page.address();
        let (page, code) = address.split_once("/#code=").unwrap();
        assert_eq!(page, format!("http://{}", self.host()));
        code.to_owned()
    }

    fn host(&self) -> String {
        format!("{}:{}", self.page.host, self.page.port)
    }

    fn first_address(&self) -> SocketAddr {
        self.page.listeners[0].local_addr().unwrap()
    }

    /// Send exactly this and read the whole answer.
    fn raw_at(address: SocketAddr, request: &[u8]) -> Answer {
        let mut stream = TcpStream::connect(address).unwrap();
        let wait = Some(Duration::from_secs(20));
        stream.set_read_timeout(wait).unwrap();
        let _ = stream.write_all(request);
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        let text = String::from_utf8_lossy(&answer).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or_default();
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok());
        Answer {
            status: status.unwrap_or(0),
            head: head.to_owned(),
            body: body.to_owned(),
            is_proven: false,
        }
    }

    fn raw(&self, request: &[u8]) -> Answer {
        Self::raw_at(self.first_address(), request)
    }

    /// A request with a proof. Some headers are replaced or, with "", left out.
    fn send(&self, secret: &str, target: &str, body: &str, other: &[(&str, &str)]) -> Answer {
        let value = hex(&random_bytes::<32>());
        self.send_at(self.first_address(), secret, target, body, &value, other)
    }

    fn send_at(
        &self,
        address: SocketAddr,
        secret: &str,
        target: &str,
        body: &str,
        value: &str,
        other: &[(&str, &str)],
    ) -> Answer {
        let (host, hash) = (self.host(), digest(body.as_bytes()));
        let (origin, length) = (format!("http://{host}"), body.len().to_string());
        let proof = prove(secret, &["request", value, target, &hash]);
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Origin", &origin),
            ("Sec-Fetch-Site", "same-origin"),
            ("Content-Type", "application/json"),
            ("Content-Length", &length),
            ("X-Mytopus-Value", value),
            ("X-Mytopus-Body", &hash),
            ("X-Mytopus-Proof", &proof),
        ];
        for (name, value) in other {
            headers.retain(|(n, _)| n != name);
            if !value.is_empty() {
                headers.push((name, value));
            }
        }
        let mut text = format!("POST {target} HTTP/1.1\r\n");
        for (name, value) in headers {
            text.push_str(&format!("{name}: {value}\r\n"));
        }
        let mut answer = Self::raw_at(address, format!("{text}\r\n{body}").as_bytes());
        let status = answer.status.to_string();
        let lines = ["answer", value, &status, &digest(answer.body.as_bytes())];
        let proof = format!("X-Mytopus-Proof: {}", prove(secret, &lines));
        answer.is_proven = answer.head.lines().any(|line| line == proof);
        answer
    }

    /// What the page does with the code in its address.
    fn trade(&self, code: &str) -> Option<String> {
        let value = hex(&random_bytes::<32>());
        let answer = self.send_at(self.first_address(), code, "/key", "", &value, &[]);
        assert_eq!(answer.status == 200, answer.is_proven, "{answer:?}");
        assert_eq!(answer.body, "");
        answer.is_proven.then(|| key_from(code, &value))
    }

    fn ask(&self, method: &str, body: &str) -> Answer {
        let answer = self.send(&self.key, &format!("/api/{method}"), body, &[]);
        assert!(answer.is_proven, "{answer:?}");
        answer
    }

    fn get(&self, path: &str) -> Answer {
        let host = self.host();
        self.raw(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
    }

    fn wait_for_visitors(&self, count: usize) {
        let end = Instant::now() + Duration::from_secs(8);
        while hold(&self.page.visitors).len() != count {
            assert!(Instant::now() < end, "there are never {count} connections");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn the_screens_can_ask() {
    let server = start(Browser::Here);
    let answer = server.ask("state", "{}");
    assert_eq!(answer.status, 200);
    assert_eq!(answer.json()["phase"], "new");
    let answer = server.ask("items.list", "{}");
    assert_eq!(answer.status, 400);
    assert_eq!(answer.json()["code"], "not_ready");
    let name = json!({"computer_name": "Desk ö"}).to_string();
    assert_eq!(server.ask("setup.create", &name).status, 200);
    let state = server.ask("state", "{}").json();
    assert_eq!(state["computer"]["name"], "Desk ö");
    // A body that needs many parts.
    let text = "ö".repeat(90_000);
    let fact = json!({"kind": "fact", "area": "personal", "title": "Long", "text": text});
    let answer = server.ask("items.save", &fact.to_string());
    assert_eq!(answer.status, 200, "{answer:?}");
    for broken in ["", "{", "[1", "\u{0}"] {
        let answer = server.ask("state", broken);
        assert_eq!(answer.status, 400);
        assert_eq!(answer.json()["code"], "invalid");
    }
    // The page only wants to know whether this is still the program.
    let answer = server.send(&server.key, "/hello", "", &[]);
    assert!(answer.is_proven && answer.status == 200 && answer.body.is_empty());
}

#[test]
fn nobody_else_can_ask() {
    let server = start(Browser::Here);
    let (host, key) = (server.host(), &server.key);
    let hash = digest(b"{}");
    let proof = |secret: &str, value: &str, target: &str, hash: &str| {
        prove(secret, &["request", value, target, hash])
    };
    let right = proof(key, "1", "/api/state", &hash);
    let nearly = format!("{}x", &right[..63]);
    let of_the_answer = prove(key, &["answer", "1", "/api/state", &hash]);
    let given = |proof: &'static str| ("X-Mytopus-Proof", proof);
    let leak = |text: String| -> &'static str { text.leak() };
    let (right, nearly) = (leak(right), leak(nearly));
    let value = ("X-Mytopus-Value", "1");
    let refused: &[(u16, &[(&str, &str)])] = &[
        (401, &[given("")]),
        (401, &[("X-Mytopus-Value", "")]),
        (401, &[("X-Mytopus-Body", "")]),
        (401, &[value, given(nearly)]),
        (401, &[value, given(&right[..63])]),
        // Proofs for something else, and one from somebody else.
        (401, &[("X-Mytopus-Value", "2"), given(right)]),
        (
            401,
            &[value, given(leak(proof(key, "1", "/api/open", &hash)))],
        ),
        (
            401,
            &[value, given(leak(proof(key, "1", "/api/state", "x")))],
        ),
        (401, &[value, given(leak(of_the_answer))]),
        (
            401,
            &[value, given(leak(proof("", "1", "/api/state", &hash)))],
        ),
        // Without a proof, nobody can make the program read much.
        (401, &[given(""), ("Content-Length", "40000000")]),
        // A page of somebody else in the same browser.
        (403, &[("Origin", "https://example.com")]),
        (403, &[("Origin", "null")]),
        (403, &[("Origin", "http://localhost:3000")]),
        (403, &[("Sec-Fetch-Site", "cross-site")]),
        (403, &[("Sec-Fetch-Site", "same-site")]),
        // Names that point to this computer, but are not the one of this start.
        (
            403,
            &[("Host", "example.com"), ("Origin", "http://example.com")],
        ),
        (403, &[("Host", "127.0.0.1")]),
        (403, &[("Host", "localhost")]),
        (403, &[("Host", leak(format!("{host}.example.com")))]),
        (403, &[("Host", leak(format!("{host}@example.com")))]),
        (400, &[("Host", "")]),
        (415, &[("Content-Type", "text/plain")]),
        (415, &[("Content-Type", "")]),
    ];
    for (expected, headers) in refused {
        let answer = server.send(key, "/api/state", "{}", headers);
        assert_eq!(answer.status, *expected, "{headers:?}");
        assert!(!answer.head.contains("X-Mytopus-Proof"), "{headers:?}");
        assert_eq!(answer.body, "");
    }
    // The page learns from the program itself when something is wrong with its request.
    let wrong: &[(u16, &[(&str, &str)])] = &[
        (411, &[("Content-Length", "")]),
        (411, &[("Content-Length", "-1")]),
        (411, &[("Transfer-Encoding", "chunked")]),
        (413, &[("Content-Length", "99999999999")]),
        (413, &[("Content-Length", "99999999999999999999999999")]),
        // Less than what was proven.
        (400, &[("Content-Length", "1")]),
    ];
    for (expected, headers) in wrong {
        let answer = server.send(key, "/api/state", "{}", headers);
        assert_eq!((answer.status, answer.is_proven), (*expected, true));
    }
    let twice = format!(
        "POST /api/state HTTP/1.1\r\nHost: {host}\r\nX-Mytopus-Value: 1\r\nX-Mytopus-Body: {hash}\r\n\
         X-Mytopus-Proof: x\r\nX-Mytopus-Proof: {right}\r\nContent-Type: application/json\r\n\
         Content-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(server.raw(twice.as_bytes()).status, 400);
    let once = twice.replace("X-Mytopus-Proof: x\r\n", "");
    assert_eq!(server.raw(once.as_bytes()).status, 200);
}

#[test]
fn the_code_works_once() {
    let server = start(Browser::Here);
    assert!(!server.page.is_waiting());
    let code = server.code();
    // Somebody else tries. That must not use up the code of the person.
    assert_eq!(server.trade("0123"), None);
    assert!(server.page.is_waiting());
    // The code is no key.
    assert_eq!(server.send(&code, "/api/state", "{}", &[]).status, 401);
    let second = server.trade(&code).unwrap();
    assert!(!server.page.is_waiting());
    assert_eq!(server.trade(&code), None);
    assert_eq!(server.send(&code, "/api/state", "{}", &[]).status, 401);
    // Both pages work, and each has its own key.
    assert_ne!(second, server.key);
    for key in [&second, &server.key] {
        assert!(server.send(key, "/api/state", "{}", &[]).is_proven);
    }
    // Only the newest address counts, and only for a while.
    let (old, new) = (server.code(), server.code());
    assert_eq!(server.trade(&old), None);
    let left = hold(&server.page.code).as_ref().unwrap().until - Instant::now();
    assert!(left > Duration::from_secs(60) && left <= TIME_FOR_CODE);
    assert!(server.page.is_waiting());
    hold(&server.page.code).as_mut().unwrap().until = Instant::now();
    assert!(!server.page.is_waiting());
    assert_eq!(server.trade(&new), None);
    assert_eq!(hold(&server.page.keys).len(), 2);
}

#[test]
fn the_address_is_new_each_time() {
    let servers = [start(Browser::Here), start(Browser::Here)];
    assert_ne!(servers[0].page.host, servers[1].page.host);
    if !cfg!(target_os = "macos") {
        assert!(servers.iter().all(|s| s.page.host.starts_with("127.")));
    }
    let host = servers[1].host();
    let foreign = format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n");
    assert_eq!(servers[0].raw(foreign.as_bytes()).status, 403);
}

/// For a Mac and for tunnels.
#[test]
fn names_below_localhost() {
    let server = start(Browser::Elsewhere);
    let name = server.page.host.strip_suffix(".localhost").unwrap();
    assert_eq!(name.len(), 12);
    assert_eq!(server.get("/").status, 200);
    // The browser chooses one of two addresses, so nobody else can have the other one.
    let port = server.page.port;
    for ip in [Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()] {
        let address = SocketAddr::new(ip, port);
        if server.page.listeners.len() == 1 && address.is_ipv6() {
            continue; // this computer does not have it
        }
        let answer = server.send_at(address, &server.key, "/api/state", "{}", "1", &[]);
        assert!(answer.is_proven, "{address}");
        assert!(TcpListener::bind(address).is_err(), "{address}");
    }
    // The other end of a tunnel can have another port.
    let host = format!("{}:9000", server.page.host);
    let origin = format!("http://{host}");
    let elsewhere = [("Host", host.as_str()), ("Origin", &origin)];
    let answer = server.send(&server.key, "/api/state", "{}", &elsewhere);
    assert!(answer.is_proven);
}

#[test]
fn files_of_the_screens() {
    let server = start(Browser::Here);
    let answer = server.get("/");
    assert_eq!(answer.status, 200);
    assert!(
        answer
            .head
            .contains("Content-Type: text/html; charset=utf-8\r\n")
    );
    assert!(answer.head.contains("default-src 'none'"));
    assert!(answer.body.contains("<div id=\"app\">"));
    let answer = server.get("/main.js?x=1");
    assert_eq!(answer.status, 200);
    assert!(answer.head.contains("Content-Type: text/javascript"));
    for path in [
        "/../Cargo.toml",
        "/%2e%2e/x",
        "//main.js",
        "/main.js/",
        "/api/state",
        "/key",
        "x",
        "/\u{0}",
    ] {
        assert_eq!(server.get(path).status, 404, "{path}");
    }
    assert_eq!(server.send(&server.key, "/", "", &[]).status, 404);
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
    let server = start(Browser::Here);
    let host = server.host();
    let long = format!(
        "GET / HTTP/1.1\r\nHost: {host}\r\nX: {}\r\n\r\n",
        "x".repeat(40_000)
    );
    for (expected, request) in [
        (431, long.as_str()),
        (400, "\r\n\r\n"),
        (400, "GET /\r\n\r\n"),
        (400, "GET / HTTP/2\r\n\r\n"),
        (400, "GET / HTTP/1.1\r\n\r\n"),
        (400, "GET / HTTP/1.1\r\nHost HOST\r\n\r\n"),
        (400, "GET / HTTP/1.1\r\nHost: HOST\r\n folded: x\r\n\r\n"),
        (405, "OPTIONS /api/state HTTP/1.1\r\nHost: HOST\r\n\r\n"),
        (405, "DELETE /api/state HTTP/1.1\r\nHost: HOST\r\n\r\n"),
        (415, "POST / HTTP/1.1\r\nHost: HOST\r\n\r\n"),
    ] {
        let request = request.replace("HOST", &host);
        let start = &request[..request.len().min(60)];
        assert_eq!(server.raw(request.as_bytes()).status, expected, "{start}");
    }
    assert_eq!(server.raw(b"\xff\xfe\x00 / HTTP/1.1\r\n\r\n").status, 400);
}

/// Another person on this computer can open as many connections as they want.
#[test]
fn silent_connections_do_not_keep_the_person_out() {
    let server = start(Browser::Here);
    server.wait_for_visitors(0);
    let connect = || TcpStream::connect(server.first_address()).unwrap();
    let mut silent: Vec<_> = (0..MAX_VISITORS).map(|_| connect()).collect();
    server.wait_for_visitors(MAX_VISITORS);
    for _ in 0..5 {
        silent.extend((0..20).map(|_| connect()));
        assert_eq!(server.get("/").status, 200);
        assert_eq!(server.ask("state", "{}").status, 200);
        assert!(hold(&server.page.visitors).len() <= MAX_VISITORS);
    }
    // Even if they stay, nobody waits for them for long.
    server.wait_for_visitors(0);
    drop(silent);
    assert_eq!(server.ask("state", "{}").status, 200);
}

/// A page of the person never has to go for a stranger, however long its request takes.
#[test]
fn a_known_page_keeps_its_place() {
    let server = start(Browser::Here);
    server.wait_for_visitors(0);
    let (host, hash) = (server.host(), digest(b"{}"));
    let proof = prove(&server.key, &["request", "1", "/api/state", &hash]);
    let head = format!(
        "POST /api/state HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Content-Length: 2\r\nX-Mytopus-Value: 1\r\nX-Mytopus-Body: {hash}\r\n\
         X-Mytopus-Proof: {proof}\r\n\r\n{{"
    );
    let mut slow = TcpStream::connect(server.first_address()).unwrap();
    slow.write_all(head.as_bytes()).unwrap();
    let is_known = |v: &Arc<Visitor>| v.is_known.load(Ordering::SeqCst);
    let end = Instant::now() + Duration::from_secs(8);
    while !hold(&server.page.visitors).iter().any(is_known) {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(5));
    }
    let connect = |_| TcpStream::connect(server.first_address()).unwrap();
    let silent: Vec<_> = (0..MAX_VISITORS * 2).map(connect).collect();
    assert_eq!(server.get("/").status, 200);
    slow.write_all(b"}").unwrap();
    let mut answer = String::new();
    slow.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    drop(silent);
}
