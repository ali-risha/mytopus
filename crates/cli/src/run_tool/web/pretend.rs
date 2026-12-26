//! A small web server for tests. It can do what real ones only do on a bad day, such as to stop in
//! the middle of an answer. The tests of the whole program use it as well.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    /// The value of a header. If it is there twice, this shows both.
    pub fn header(&self, name: &str) -> String {
        let all = self.headers.iter().filter(|(found, _)| found == name);
        let all: Vec<&str> = all.map(|(_, value)| value.as_str()).collect();
        all.join(" AND ")
    }

    pub fn message(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }
}

/// The way back. If nothing was sent at the end, or a stream has no end, the connection breaks
/// off.
pub struct Reply {
    out: TcpStream,
    is_complete: bool,
}

impl Reply {
    fn write(&mut self, text: &str) {
        // The other side may be gone, which is what some tests want.
        let _ = self.out.write_all(text.as_bytes());
    }

    fn head(&mut self, status: u16, headers: &[(&str, &str)]) {
        let headers = headers.iter().map(|(n, value)| format!("{n}: {value}\r\n"));
        let headers: String = headers.collect();
        self.write(&format!("HTTP/1.1 {status} Test\r\n{headers}\r\n"));
    }

    pub fn send(&mut self, status: u16, headers: &[(&str, &str)], body: &str) {
        let size = body.len().to_string();
        self.head(status, &[headers, &[("Content-Length", &size)]].concat());
        self.write(body);
        self.is_complete = true;
    }

    pub fn json(&mut self, body: &Value) {
        let kind = ("Content-Type", "application/json");
        self.send(200, &[kind], &body.to_string());
    }

    /// Begins a stream of events.
    pub fn stream(&mut self, headers: &[(&str, &str)]) {
        let own = [
            ("Content-Type", "text/event-stream; charset=utf-8"),
            ("Transfer-Encoding", "chunked"),
        ];
        self.head(200, &[headers, &own].concat());
    }

    pub fn event(&mut self, text: &str) {
        let text = format!("{text}\n\n");
        self.write(&format!("{:x}\r\n{text}\r\n", text.len()));
    }

    pub fn message(&mut self, message: &Value) {
        self.event(&format!("event: message\ndata: {message}"));
    }

    /// The end of a stream.
    pub fn end(&mut self) {
        self.write("0\r\n\r\n");
        self.is_complete = true;
    }

    /// Waits until the other side hangs up.
    pub fn wait_for_the_end(&mut self) {
        let mut rest = [0; 64];
        while matches!(self.out.read(&mut rest), Ok(1..)) {}
    }
}

/// Everything it was asked can be seen afterwards.
pub struct Pretend {
    pub url: String,
    seen: Arc<Mutex<Vec<Request>>>,
    connections: Arc<Mutex<usize>>,
}

impl Pretend {
    /// It runs until the tests end.
    pub fn new(answer: impl Fn(&Request, &mut Reply) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let web = Self {
            url: format!("http://{}/mcp", listener.local_addr().unwrap()),
            seen: Arc::default(),
            connections: Arc::default(),
        };
        let (seen, connections) = (web.seen.clone(), web.connections.clone());
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                *connections.lock().unwrap() += 1;
                let (answer, seen) = (answer.clone(), seen.clone());
                thread::spawn(move || talk(&connection, &*answer, &seen));
            }
        });
        web
    }

    pub fn seen(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }

    pub fn connections(&self) -> usize {
        *self.connections.lock().unwrap()
    }
}

fn talk(
    connection: &TcpStream,
    answer: &dyn Fn(&Request, &mut Reply),
    seen: &Mutex<Vec<Request>>,
) -> io::Result<()> {
    let mut input = BufReader::new(connection);
    loop {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line.trim_end().is_empty() {
                break;
            }
            lines.push(line.trim_end().to_owned());
        }
        let mut lines = lines.iter();
        let first = lines.next().cloned().unwrap_or_default();
        let mut first = first.split(' ').map(str::to_owned);
        let headers = lines.filter_map(|line| line.split_once(':'));
        let mut request = Request {
            method: first.next().unwrap_or_default(),
            path: first.next().unwrap_or_default(),
            headers: headers
                .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
                .collect(),
            body: String::new(),
        };
        let size = request.header("content-length").parse().unwrap_or(0);
        input
            .by_ref()
            .take(size)
            .read_to_string(&mut request.body)?;
        seen.lock().unwrap().push(request.clone());
        let mut reply = Reply {
            out: connection.try_clone()?,
            is_complete: false,
        };
        answer(&request, &mut reply);
        if !reply.is_complete {
            return Ok(());
        }
    }
}
