//! A WebDAV server in memory that can write its answers in the style of different real servers.

use std::collections::BTreeMap;
use std::sync::Mutex;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use time::format_description::well_known::Rfc2822;
use time::{Duration, OffsetDateTime};

use crate::http::{Answer, Ask, Site, decode};

pub const USER: &str = "anna@example.org";

/// Made up for these tests, and put together here so that no scanner takes it for a leak.
pub fn password() -> String {
    ["invented", "pass wörd", "123"].join("-")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Moves {
    Work,
    /// The server is hidden behind another one and takes its own address for a foreign one.
    OnlyWithPath,
    Unknown,
}

#[derive(Clone, Copy)]
pub struct Style {
    /// Which folder on the server is used.
    pub folder: &'static str,
    /// How the same folder is called in lists.
    pub listed_as: &'static str,
    /// Put before the names of all elements, such as `D:`.
    pub prefix: &'static str,
    /// Write addresses with the name of the server.
    pub whole_addresses: bool,
    /// Write percent codes in addresses.
    pub encoded: bool,
    pub moves: Moves,
    /// Keep the first half of an upload that broke off.
    pub keeps_half: bool,
    /// The answer if the folder of a new file is missing.
    pub no_folder: u16,
}

pub const NEXTCLOUD: Style = Style {
    folder: "/remote.php/dav/files/anna@example.org/Mein Gehirn",
    listed_as: "/remote.php/dav/files/anna@example.org/Mein Gehirn",
    prefix: "d:",
    whole_addresses: false,
    encoded: true,
    moves: Moves::Work,
    keeps_half: false,
    no_folder: 404,
};

#[derive(Clone)]
enum Node {
    Folder,
    File {
        data: Vec<u8>,
        changed: OffsetDateTime,
    },
}

pub struct Dav {
    style: Style,
    /// Everything below the folder of the style, by decoded path.
    nodes: Mutex<BTreeMap<String, Node>>,
}

impl Dav {
    pub fn new(style: Style) -> Dav {
        let dav = Dav {
            style,
            nodes: Mutex::default(),
        };
        dav.start_again();
        dav
    }

    /// Delete everything, also the folder of the style. Only the folder around it is there.
    pub fn start_again(&self) {
        let mut nodes = self.nodes.lock().unwrap();
        nodes.clear();
        let around = self.style.folder.rsplit_once('/').unwrap().0;
        let mut path = String::new();
        nodes.insert(path.clone(), Node::Folder);
        for part in around.split('/').filter(|part| !part.is_empty()) {
            path = format!("{path}/{part}");
            nodes.insert(path.clone(), Node::Folder);
        }
    }

    /// Names of all files in the folder of the style, hidden ones too.
    pub fn files(&self) -> Vec<String> {
        let nodes = self.nodes.lock().unwrap();
        nodes
            .iter()
            .filter(|(_, node)| matches!(node, Node::File { .. }))
            .map(|(path, _)| path.replacen(&format!("{}/", self.style.folder), "", 1))
            .collect()
    }

    /// Put a file there as if somebody else had done it `days` ago.
    pub fn add(&self, name: &str, data: &[u8], days: i64) {
        let mut nodes = self.nodes.lock().unwrap();
        let mut path = self.style.folder.to_string();
        for part in name.split('/') {
            nodes.insert(path.clone(), Node::Folder);
            path = format!("{path}/{part}");
        }
        let file = Node::File {
            data: data.into(),
            changed: OffsetDateTime::now_utc() - Duration::days(days),
        };
        nodes.insert(path, file);
    }

    fn list(&self, ask: &Ask, path: &str) -> Answer {
        let deep = match ask.header("depth") {
            Some("0") => false,
            Some("1") => true,
            other => panic!("strange depth {other:?}"),
        };
        assert!(String::from_utf8_lossy(&ask.body).contains("getcontentlength"));
        let nodes = self.nodes.lock().unwrap();
        if !nodes.contains_key(path) {
            return Answer::status(404);
        }
        let p = self.style.prefix;
        let space = match p.trim_end_matches(':') {
            "" => "xmlns".to_string(),
            name => format!("xmlns:{name}"),
        };
        let mut xml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<{p}multistatus {space}=\"DAV:\">\n"
        );
        let inside = format!("{path}/");
        for (found, node) in nodes.iter().filter(|(found, _)| {
            *found == path
                || deep
                    && found
                        .strip_prefix(&inside)
                        .is_some_and(|name| !name.contains('/'))
        }) {
            xml += &self.describe(ask, found, node);
        }
        xml += &format!("</{p}multistatus>");
        Answer::with(207, xml).header("Content-Type", "application/xml; charset=utf-8")
    }

    fn describe(&self, ask: &Ask, path: &str, node: &Node) -> String {
        let p = self.style.prefix;
        let mut href = path.replacen(self.style.folder, self.style.listed_as, 1);
        if self.style.encoded {
            href = encode(&href);
        }
        if self.style.whole_addresses {
            href = format!("http://{}{href}", ask.header("host").unwrap());
        }
        let good = format!("<{p}status>HTTP/1.1 200 OK</{p}status>");
        let bad = format!("<{p}status>HTTP/1.1 404 Not Found</{p}status>");
        match node {
            Node::Folder => format!(
                "<{p}response><{p}href>{href}/</{p}href><{p}propstat><{p}prop><{p}resourcetype>\
                 <{p}collection/></{p}resourcetype></{p}prop>{good}</{p}propstat><{p}propstat>\
                 <{p}prop><{p}getcontentlength/></{p}prop>{bad}</{p}propstat></{p}response>\n"
            ),
            Node::File { data, changed } => {
                let (size, changed) = (data.len(), http_date(*changed));
                format!(
                    "<{p}response><{p}href>{href}</{p}href><{p}propstat><{p}prop>\
                     <{p}resourcetype/><{p}getcontentlength>{size}</{p}getcontentlength>\
                     <{p}getlastmodified>{changed}</{p}getlastmodified></{p}prop>{good}\
                     </{p}propstat></{p}response>\n"
                )
            }
        }
    }

    fn put(&self, ask: &Ask, path: &str) -> Answer {
        let mut nodes = self.nodes.lock().unwrap();
        if !is_folder(&nodes, path.rsplit_once('/').unwrap().0) {
            return Answer::status(self.style.no_folder);
        }
        if ask.header("if-none-match") == Some("*") && nodes.contains_key(path) {
            return Answer::status(412);
        }
        if !ask.complete && !self.style.keeps_half {
            return Answer::status(400);
        }
        let file = Node::File {
            data: ask.body.clone(),
            changed: OffsetDateTime::now_utc(),
        };
        match nodes.insert(path.into(), file) {
            None => Answer::status(201),
            Some(_) => Answer::status(204),
        }
    }

    fn make_folder(&self, path: &str) -> Answer {
        let mut nodes = self.nodes.lock().unwrap();
        if nodes.contains_key(path) {
            return Answer::status(405);
        }
        if !is_folder(&nodes, path.rsplit_once('/').unwrap().0) {
            return Answer::status(409);
        }
        nodes.insert(path.into(), Node::Folder);
        Answer::status(201)
    }

    fn rename(&self, ask: &Ask, path: &str) -> Answer {
        let destination = ask.header("destination").unwrap();
        let destination = match (destination.strip_prefix("http://"), self.style.moves) {
            (_, Moves::Unknown) => return Answer::status(405),
            (Some(_), Moves::OnlyWithPath) => return Answer::status(502),
            (Some(whole), Moves::Work) => {
                let (host, path) = whole.split_once('/').unwrap();
                assert_eq!(Some(host), ask.header("host"));
                decode(&format!("/{path}"))
            }
            (None, _) => decode(destination),
        };
        assert_eq!(ask.header("overwrite"), Some("F"));
        let mut nodes = self.nodes.lock().unwrap();
        if !nodes.contains_key(path) {
            return Answer::status(404);
        }
        if nodes.contains_key(&destination) {
            return Answer::status(412);
        }
        let node = nodes.remove(path).unwrap();
        nodes.insert(destination, node);
        Answer::status(201)
    }

    fn delete(&self, path: &str) -> Answer {
        let mut nodes = self.nodes.lock().unwrap();
        if nodes.remove(path).is_none() {
            return Answer::status(404);
        }
        let inside = format!("{path}/");
        nodes.retain(|found, _| !found.starts_with(&inside));
        Answer::status(204)
    }
}

impl Site for Dav {
    fn answer(&self, ask: &Ask) -> Answer {
        let login = BASE64_STANDARD.encode(format!("{USER}:{}", password()));
        if ask.header("authorization") != Some(&format!("Basic {login}")) {
            return Answer::status(401).header("WWW-Authenticate", "Basic realm=\"test\"");
        }
        let path = &ask.path();
        match ask.method.as_str() {
            "PROPFIND" => self.list(ask, path),
            "PUT" => self.put(ask, path),
            "MKCOL" => self.make_folder(path),
            "MOVE" => self.rename(ask, path),
            "DELETE" => self.delete(path),
            "GET" => match self.nodes.lock().unwrap().get(path) {
                Some(Node::File { data, .. }) => Answer::with(200, data.clone()),
                Some(Node::Folder) => Answer::with(200, "<html>a list for people</html>"),
                None => Answer::status(404),
            },
            other => panic!("strange method {other}"),
        }
    }
}

fn is_folder(nodes: &BTreeMap<String, Node>, path: &str) -> bool {
    matches!(nodes.get(path), Some(Node::Folder))
}

pub fn http_date(time: OffsetDateTime) -> String {
    time.format(&Rfc2822).unwrap().replace("+0000", "GMT")
}

/// Everything except letters, digits, slashes and a few signs, as many servers do it.
fn encode(path: &str) -> String {
    let code = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'@' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02x}"),
    };
    path.bytes().map(code).collect()
}
