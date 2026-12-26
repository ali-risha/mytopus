//! An S3 server in memory. It checks the signature of every request from what really arrived, with
//! code of its own.

use std::collections::BTreeMap;
use std::sync::Mutex;

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::http::{Answer, Ask, Site, decode};

pub const REGION: &str = "eu-test-1";
pub const BUCKET: &str = "my-bucket";

/// Both are made up, and put together here so that no scanner takes them for a leak.
pub fn key_id() -> String {
    ["AK", "NOT", "REAL"].join("")
}

pub fn secret() -> String {
    ["this", "is/not+a", "real", "secret"].join("/")
}

/// What the server does with "only if the name is free".
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Works,
    /// It says that it does not know this.
    Refused,
    /// It says nothing and replaces the file.
    Ignored,
}

pub struct Bucket {
    pub condition: Condition,
    /// Names per page of a list.
    pub page: usize,
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Bucket {
    pub fn new(condition: Condition, page: usize) -> Bucket {
        Bucket {
            condition,
            page,
            objects: Mutex::default(),
        }
    }

    pub fn add(&self, key: &str, data: &[u8]) {
        self.objects.lock().unwrap().insert(key.into(), data.into());
    }

    pub fn keys(&self) -> Vec<String> {
        self.objects.lock().unwrap().keys().cloned().collect()
    }

    fn list(&self, ask: &Ask) -> Answer {
        let query: BTreeMap<_, _> = ask.query().into_iter().collect();
        assert_eq!(query["list-type"], "2");
        let prefix = &query["prefix"];
        let after = query.get("continuation-token").map(|token| {
            // Tokens can look like anything.
            token.strip_prefix("t+/=&").unwrap().to_string()
        });
        let objects = self.objects.lock().unwrap();
        let mut rest = objects
            .iter()
            .filter(|(key, _)| key.starts_with(prefix) && Some(*key) > after.as_ref());
        let page: Vec<_> = rest.by_ref().take(self.page).collect();
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">",
        );
        for (key, data) in &page {
            let (key, size) = (escape(key), data.len());
            xml += &format!("<Contents><Key>{key}</Key><Size>{size}</Size></Contents>");
        }
        if let (Some(_), Some((last, _))) = (rest.next(), page.last()) {
            xml += &format!(
                "<IsTruncated>true</IsTruncated><NextContinuationToken>{}\
                 </NextContinuationToken>",
                escape(&format!("t+/=&{last}"))
            );
        } else {
            xml += "<IsTruncated>false</IsTruncated>";
        }
        Answer::with(200, xml + "</ListBucketResult>")
    }

    fn put(&self, ask: &Ask, key: &str) -> Answer {
        let mut objects = self.objects.lock().unwrap();
        if let Some(condition) = ask.header("if-none-match") {
            assert_eq!(condition, "*");
            match self.condition {
                Condition::Works if objects.contains_key(key) => {
                    return error(412, "PreconditionFailed");
                }
                Condition::Refused => return error(501, "NotImplemented"),
                _ => {}
            }
        }
        objects.insert(key.into(), ask.body.clone());
        Answer::status(200)
    }
}

impl Site for Bucket {
    fn answer(&self, ask: &Ask) -> Answer {
        // A real server never keeps half of an upload.
        if !ask.complete {
            return error(400, "IncompleteBody");
        }
        if let Some(refusal) = check_signature(ask) {
            return refusal;
        }
        let path = ask.path();
        let Some(rest) = path.strip_prefix(&format!("/{BUCKET}")) else {
            return error(404, "NoSuchBucket");
        };
        let key = rest.trim_start_matches('/');
        match (ask.method.as_str(), key) {
            ("GET", "") => self.list(ask),
            ("GET", key) => match self.objects.lock().unwrap().get(key) {
                Some(data) => Answer::with(200, data.clone()),
                None => error(404, "NoSuchKey"),
            },
            ("PUT", key) => self.put(ask, key),
            ("DELETE", key) => {
                self.objects.lock().unwrap().remove(key);
                Answer::status(204)
            }
            (other, _) => panic!("strange method {other}"),
        }
    }
}

pub fn error(status: u16, code: &str) -> Answer {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{code}</Code>\
         <Message>text of the server</Message></Error>"
    );
    Answer::with(status, xml)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

/// Nothing if the signature is right.
fn check_signature(ask: &Ask) -> Option<Answer> {
    let authorization = ask.header("authorization").unwrap();
    let rest = authorization
        .strip_prefix("AWS4-HMAC-SHA256 Credential=")
        .unwrap();
    let (credential, rest) = rest.split_once(", SignedHeaders=").unwrap();
    let (names, signature) = rest.split_once(", Signature=").unwrap();
    let (id, scope) = credential.split_once('/').unwrap();
    if id != key_id() {
        return Some(error(403, "InvalidAccessKeyId"));
    }
    let time = ask.header("x-amz-date").unwrap();
    assert_eq!(scope, format!("{}/{REGION}/s3/aws4_request", &time[..8]));

    // The hash of the content must be right, or the content was changed on the way.
    let content: String = hex(&Sha256::digest(&ask.body));
    assert_eq!(ask.header("x-amz-content-sha256"), Some(content.as_str()));
    // Everything that matters must be signed.
    let signed: Vec<&str> = names.split(';').collect();
    for (name, _) in &ask.headers {
        let name = name.to_ascii_lowercase();
        let matters = name.starts_with("x-amz-") || name == "host" || name.starts_with("if-");
        assert!(!matters || signed.contains(&name.as_str()), "{name}");
    }

    let (path, query) = ask.target.split_once('?').unwrap_or((&ask.target, ""));
    let mut query: Vec<&str> = query.split('&').collect();
    query.sort_unstable();
    let mut text = format!("{}\n{path}\n{}\n", ask.method, query.join("&"));
    for name in &signed {
        text += &format!("{name}:{}\n", ask.header(name).unwrap());
    }
    text += &format!("\n{names}\n{content}");
    let text = format!(
        "AWS4-HMAC-SHA256\n{time}\n{scope}\n{}",
        hex(&Sha256::digest(text))
    );
    let mut key = format!("AWS4{}", secret()).into_bytes();
    for part in scope.split('/').chain([text.as_str()]) {
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).unwrap();
        mac.update(part.as_bytes());
        key = mac.finalize().into_bytes().to_vec();
    }
    (hex(&key) != signature).then(|| error(403, "SignatureDoesNotMatch"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The decoded parts of the query.
trait Query {
    fn query(&self) -> Vec<(String, String)>;
}

impl Query for Ask {
    fn query(&self) -> Vec<(String, String)> {
        let query = self.target.split_once('?').unwrap().1;
        query
            .split('&')
            .map(|pair| pair.split_once('=').unwrap())
            .map(|(name, value)| (decode(name), decode(value)))
            .collect()
    }
}
