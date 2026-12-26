//! A small web server inside the test program, and the wire to it, which can be cut at a chosen
//! moment.

use std::io::{Cursor, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// A request, taken apart.
#[derive(Clone)]
pub struct Ask {
    pub method: String,
    /// Exactly as it was sent, with the query.
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// False if the connection ended in the middle of the body.
    pub complete: bool,
}

impl Ask {
    /// The decoded path without a slash at the end.
    pub fn path(&self) -> String {
        let path = self.target.split('?').next().unwrap();
        decode(path.trim_end_matches('/'))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// What the server says.
#[derive(Clone, Default)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Don't tell the length before.
    pub chunked: bool,
}

impl Answer {
    pub fn status(status: u16) -> Answer {
        Answer {
            status,
            ..Answer::default()
        }
    }

    pub fn with(status: u16, body: impl Into<Vec<u8>>) -> Answer {
        Answer {
            status,
            body: body.into(),
            ..Answer::default()
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Answer {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// What the server does with requests.
pub trait Site: Send + Sync + 'static {
    fn answer(&self, ask: &Ask) -> Answer;
}

/// Where to cut the wire.
#[derive(Clone, Copy)]
pub enum Cut {
    /// After so many bytes of the request.
    Request(usize),
    /// The server gets the whole request, but only so many bytes of the answer come back.
    Answer(usize),
}

pub struct Server<S> {
    pub site: Arc<S>,
    plans: Arc<Plans>,
    threads: Vec<JoinHandle<()>>,
    port: u16,
}

#[derive(Default)]
struct Plans {
    answers: Mutex<Vec<(String, Answer)>>,
    cuts: Mutex<Vec<(String, Cut)>>,
    asked: Mutex<Vec<Ask>>,
    stop: AtomicBool,
}

impl<S: Site> Server<S> {
    pub fn start(site: S) -> Server<S> {
        let site = Arc::new(site);
        let plans = Arc::new(Plans::default());
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let inner_port = http.server_addr().to_ip().unwrap().port();
        let mut threads = Vec::new();
        for _ in 0..4 {
            let (site, plans, http) = (site.clone(), plans.clone(), http.clone());
            threads.push(thread::spawn(move || serve(&*site, &plans, &http)));
        }
        let wire = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = wire.local_addr().unwrap().port();
        let shared = plans.clone();
        threads.push(thread::spawn(move || {
            for client in wire.incoming() {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                let server = TcpStream::connect(("127.0.0.1", inner_port)).unwrap();
                relay(client.unwrap(), server, shared.clone());
            }
        }));
        Server {
            site,
            plans,
            threads,
            port,
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Give this answer to the next request that starts like this (`PUT` or `PUT /a`), without
    /// asking the site.
    pub fn plan(&self, start: &str, answer: Answer) {
        let mut answers = self.plans.answers.lock().unwrap();
        answers.push((start.into(), answer));
    }

    /// Cut the wire during the next request that starts like this.
    pub fn cut(&self, start: &str, cut: Cut) {
        self.plans.cuts.lock().unwrap().push((start.into(), cut));
    }

    /// Everything that was asked since the last time.
    pub fn asked(&self) -> Vec<Ask> {
        std::mem::take(&mut self.plans.asked.lock().unwrap())
    }

    /// The same, shortened to method and path.
    pub fn asked_briefly(&self) -> Vec<String> {
        self.asked()
            .iter()
            .map(|ask| format!("{} {}", ask.method, ask.path()))
            .collect()
    }

    /// All planned answers and cuts must have been used.
    pub fn assert_nothing_planned(&self) {
        assert!(self.plans.answers.lock().unwrap().is_empty());
        assert!(self.plans.cuts.lock().unwrap().is_empty());
    }
}

impl<S> Drop for Server<S> {
    fn drop(&mut self) {
        self.plans.stop.store(true, Ordering::SeqCst);
        // Wake up the thread that waits for connections.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        for thread in self.threads.drain(..) {
            let result = thread.join();
            if !thread::panicking() {
                result.expect("the test server has a problem");
            }
        }
    }
}

fn serve(site: &impl Site, plans: &Plans, http: &tiny_http::Server) {
    while !plans.stop.load(Ordering::SeqCst) {
        let Some(mut request) = http.recv_timeout(Duration::from_millis(50)).unwrap() else {
            continue;
        };
        let expected = request.body_length().unwrap_or(0);
        let mut body = Vec::new();
        let complete = request.as_reader().read_to_end(&mut body).is_ok() && body.len() == expected;
        let ask = Ask {
            method: request.method().to_string(),
            target: request.url().to_string(),
            headers: request
                .headers()
                .iter()
                .map(|header| (header.field.to_string(), header.value.to_string()))
                .collect(),
            body,
            complete,
        };
        let line = format!("{} {}", ask.method, ask.target);
        let planned = take(&plans.answers, |start| line.starts_with(start));
        plans.asked.lock().unwrap().push(ask.clone());
        let answer = planned.unwrap_or_else(|| site.answer(&ask));
        let length = (!answer.chunked).then_some(answer.body.len());
        let headers = answer.headers.iter().map(|(name, value)| {
            tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
        });
        let response = tiny_http::Response::new(
            answer.status.into(),
            headers.collect(),
            Cursor::new(answer.body),
            length,
            None,
        )
        .with_chunked_threshold(usize::MAX);
        // The client may be gone.
        let _ = request.respond(response);
    }
}

/// Take the first plan that fits out of the list.
fn take<T>(plans: &Mutex<Vec<(String, T)>>, fits: impl Fn(&str) -> bool) -> Option<T> {
    let mut plans = plans.lock().unwrap();
    let found = plans.iter().position(|(start, _)| fits(start))?;
    Some(plans.remove(found).1)
}

/// Carry bytes in both directions until one side ends or a cut is planned.
fn relay(client: TcpStream, server: TcpStream, plans: Arc<Plans>) {
    client.set_nodelay(true).unwrap();
    server.set_nodelay(true).unwrap();
    let answer_left = Arc::new(Mutex::new(usize::MAX));
    let ends = Arc::new((client, server));
    let (back, left) = (ends.clone(), answer_left.clone());
    thread::spawn(move || {
        let (client, server) = &*back;
        carry(server, client, |bytes| {
            let mut left = left.lock().unwrap();
            let now = bytes.len().min(*left);
            *left -= now;
            now
        });
        hang_up(&back);
    });
    thread::spawn(move || {
        let (client, server) = &*ends;
        let mut request_left = usize::MAX;
        carry(client, server, |bytes| {
            // Every request starts at the beginning of a piece.
            let cut = take(&plans.cuts, |start| bytes.starts_with(start.as_bytes()));
            match cut {
                Some(Cut::Request(limit)) => request_left = limit,
                Some(Cut::Answer(limit)) => *answer_left.lock().unwrap() = limit,
                None => {}
            }
            let now = bytes.len().min(request_left);
            request_left -= now;
            now
        });
        hang_up(&ends);
    });
}

/// `allow` says how many bytes of a piece may pass. If that's not all, the wire is cut.
fn carry(mut from: &TcpStream, mut to: &TcpStream, mut allow: impl FnMut(&[u8]) -> usize) {
    let mut piece = vec![0; 64 * 1024];
    while let Ok(count @ 1..) = from.read(&mut piece) {
        let allowed = allow(&piece[..count]);
        if to.write_all(&piece[..allowed]).is_err() || allowed < count {
            break;
        }
    }
}

fn hang_up((client, server): &(TcpStream, TcpStream)) {
    let _ = client.shutdown(Shutdown::Both);
    let _ = server.shutdown(Shutdown::Both);
}

/// Percent codes to text. Written again here, so that the tests don't trust the tested code.
pub fn decode(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, others @ ..] = rest {
        rest = others;
        if *first == b'%' {
            let digits = std::str::from_utf8(&others[..2]).unwrap();
            bytes.push(u8::from_str_radix(digits, 16).unwrap());
            rest = &others[2..];
        } else {
            bytes.push(*first);
        }
    }
    String::from_utf8(bytes).unwrap()
}
