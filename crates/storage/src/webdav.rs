//! The copy in a web folder (WebDAV), as Nextcloud, ownCloud, network drives, web servers and many
//! providers offer it.
//!
//! A file is uploaded under a temporary name first and gets its real name in one step, so nobody
//! ever sees half of it. Servers differ a lot in how they write their lists of files. Whatever
//! they write, only names directly inside the folder we asked for are believed.

use std::collections::HashSet;
use std::mem;
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use bytes::Bytes;
use mytopus_core::remote::{Remote, RemoteError, RemoteFile, check_name};
use time::format_description::well_known::Rfc2822;
use time::{Duration, OffsetDateTime};
use ureq::http::HeaderValue;
use zeroize::Zeroizing;

use crate::names::{self, Entry};
use crate::trouble::{self, Outcome, Trouble};
use crate::turns::Turns;
use crate::web::{self, Address, Answer, Ask, Client};
use crate::xml::{self, Malformed};

/// Enough for a list of about 100,000 files in one folder.
const MAX_LIST: u64 = 64 * 1024 * 1024;
/// An unfinished file this old was left behind by a program or computer that stopped.
const LEFT_OVER: Duration = Duration::hours(24);
/// How many left-over files to remove at once.
const CLEAN_AT_ONCE: usize = 100;

const QUESTION: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?>
<propfind xmlns="DAV:"><prop><resourcetype/><getcontentlength/><getlastmodified/></prop></propfind>"#;

type Header = (&'static str, HeaderValue);

pub(crate) struct WebDav {
    client: Client,
    /// User name and password, ready to be sent. Wiped from memory at the end.
    login: Option<HeaderValue>,
    /// Folders that are known to exist.
    ready: Mutex<HashSet<String>>,
    /// Folders that were already searched for left-over files.
    cleaned: Mutex<HashSet<String>>,
    turns: Turns,
}

impl WebDav {
    pub(crate) fn open(
        url: &str,
        user: &str,
        password: Option<&str>,
        allow_http: bool,
    ) -> Result<WebDav, RemoteError> {
        Ok(WebDav {
            client: Client::new(Address::parse(url)?, allow_http)?,
            login: login(user, password.unwrap_or_default())?,
            ready: Mutex::default(),
            cleaned: Mutex::default(),
            turns: Turns::default(),
        })
    }

    fn host(&self) -> &str {
        self.client.address().host()
    }

    /// The chosen folder and then the parts of a name inside it. "" is the chosen folder itself.
    fn parts<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        let chosen = self.client.address().path.iter().map(String::as_str);
        chosen
            .chain(name.split('/').filter(|part| !part.is_empty()))
            .collect()
    }

    fn file_path(&self, name: &str) -> String {
        encode(&self.parts(name))
    }

    fn folder_path(&self, folder: &str) -> String {
        encode(&self.parts(folder)) + "/"
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[Header],
        body: Option<&[u8]>,
        expect: u64,
    ) -> Result<Answer, Trouble> {
        let mut headers = headers.to_vec();
        if let Some(login) = &self.login {
            headers.push(("authorization", login.clone()));
        }
        self.client.send_and_follow(&Ask {
            method,
            target: path,
            headers: &headers,
            body,
            expect,
        })
    }

    /// What it means that a request was answered with this status.
    fn refusal(&self, status: u16) -> Trouble {
        let host = self.host();
        if let Some(trouble) = web::explain_status(status, host) {
            return trouble;
        }
        match status {
            401 if self.login.is_none() => {
                RemoteError::Denied(format!("{host} asks for a user name and a password")).into()
            }
            401 => RemoteError::Denied(
                "the user name or the password was not accepted. If you normally confirm a login \
                 with your phone, create an \"app password\" in the settings of your account and \
                 use that one here"
                    .into(),
            )
            .into(),
            403 => RemoteError::Denied(format!(
                "{host} does not allow you to use this folder. Please check the address"
            ))
            .into(),
            423 => Trouble::passing(RemoteError::Other(format!(
                "another program is using this folder on {host}. Please try again later"
            ))),
            _ => RemoteError::Other(format!(
                "{host} does not offer a web folder (WebDAV) at this address. Nextcloud shows the \
                 right address in the settings of its page \"Files\""
            ))
            .into(),
        }
    }

    /// Ask what is at this path. With depth 1 also what is directly inside.
    fn look(&self, path: &str, depth: &'static str) -> Result<Option<Listing>, Trouble> {
        let headers = [
            ("depth", HeaderValue::from_static(depth)),
            (
                "content-type",
                HeaderValue::from_static("application/xml; charset=utf-8"),
            ),
        ];
        let answer = self.send("PROPFIND", path, &headers, Some(QUESTION), MAX_LIST)?;
        match answer.status {
            207 => {}
            404 | 410 => return Ok(None),
            status => return Err(self.refusal(status)),
        }
        let now = answer.header("date").and_then(read_date);
        let xml = answer.read("", MAX_LIST).map_err(|trouble| {
            if matches!(trouble.error, RemoteError::TooLarge(_)) {
                names::too_many().into()
            } else {
                trouble
            }
        })?;
        let items = read_items(&xml).map_err(|_| trouble::not_understood(self.host()))?;
        Ok(Some(Listing { items, now }))
    }

    /// Is there nothing at this path, a file (false) or a folder (true)?
    fn is_folder(&self, path: &str) -> Result<Option<bool>, Trouble> {
        let found = self.look(path, "0")?;
        Ok(found.map(|list| list.items.iter().any(|item| item.props.folder)))
    }

    fn entries(&self, folder: &str) -> Result<Vec<Entry>, RemoteError> {
        let path = self.folder_path(folder);
        let Some(list) = trouble::patiently(|| self.look(&path, "1"))? else {
            return Ok(Vec::new());
        };
        let inside = directly_inside(list.items, &self.parts(folder))
            .ok_or_else(|| trouble::not_understood(self.host()))?;
        if let Some(now) = list.now {
            self.clean_up(folder, &inside, now);
        }
        let entry = |(name, props): (String, Props)| {
            if props.folder {
                Entry::Folder { name }
            } else {
                Entry::File {
                    name,
                    size: props.size,
                }
            }
        };
        Ok(inside.into_iter().map(entry).collect())
    }

    /// Remove uploads that an interrupted Mytopus left behind long ago, once per folder. `now` is
    /// the time on the server, because its clock may differ from ours. Failing does no harm.
    fn clean_up(&self, folder: &str, inside: &[(String, Props)], now: OffsetDateTime) {
        if !lock(&self.cleaned).insert(folder.to_string()) {
            return;
        }
        inside
            .iter()
            .filter(|(name, props)| {
                let is_old = props.changed.is_some_and(|then| now - then > LEFT_OVER);
                names::is_unfinished(name) && !props.folder && is_old
            })
            .take(CLEAN_AT_ONCE)
            .for_each(|(name, _)| self.forget(&names::join(folder, name)));
    }

    /// Delete one of our own unfinished files. If that fails, it is cleaned up another day.
    fn forget(&self, unfinished: &str) {
        let _ = self.send("DELETE", &self.file_path(unfinished), &[], None, 0);
    }

    /// Make sure that a folder exists.
    fn prepare(&self, folder: &str) -> Result<(), Trouble> {
        if lock(&self.ready).contains(folder) {
            return Ok(());
        }
        match self.is_folder(&self.folder_path(folder))? {
            Some(true) => {}
            Some(false) => {
                return Err(RemoteError::Other(format!(
                    "on {} there is a file where a folder should be",
                    self.host()
                ))
                .into());
            }
            None => self.make_folder(&self.parts(folder))?,
        }
        lock(&self.ready).insert(folder.to_string());
        Ok(())
    }

    /// Make a folder, and the folders around it only if the server says that they are missing,
    /// because often we are not allowed to touch those.
    fn make_folder(&self, parts: &[&str]) -> Result<(), Trouble> {
        let path = encode(parts) + "/";
        let mut status = self.send("MKCOL", &path, &[], None, 0)?.status;
        if matches!(status, 404 | 409)
            && let Some((_, around)) = parts.split_last()
            && !around.is_empty()
        {
            self.make_folder(around)?;
            status = self.send("MKCOL", &path, &[], None, 0)?.status;
        }
        match status {
            // 405 means that the folder is already there.
            200 | 201 | 204 | 405 => Ok(()),
            status => Err(self.refusal(status)),
        }
    }

    /// Upload to a temporary name in the folder and return that name. Every try gets a name of
    /// its own, so that the late end of a broken upload can't spoil the next one.
    fn upload(&self, folder: &str, data: &[u8]) -> Result<String, Trouble> {
        self.prepare(folder)?;
        let name = names::join(folder, &names::unfinished_name()?);
        let trouble = match self.put(&name, &[], data) {
            Ok(200 | 201 | 204) => return Ok(name),
            Ok(404 | 409) => {
                // Somebody deleted the folder after we had looked.
                lock(&self.ready).remove(folder);
                Trouble::passing(RemoteError::Other(format!(
                    "the folder on {} disappeared",
                    self.host()
                )))
            }
            Ok(status) => self.refusal(status),
            Err(trouble) => trouble,
        };
        self.forget(&name);
        Err(trouble)
    }

    fn put(&self, name: &str, headers: &[Header], data: &[u8]) -> Result<u16, Trouble> {
        let mut headers = headers.to_vec();
        let kind = HeaderValue::from_static("application/octet-stream");
        headers.push(("content-type", kind));
        let answer = self.send("PUT", &self.file_path(name), &headers, Some(data), 0)?;
        Ok(answer.status)
    }

    /// Give an uploaded file its real name, in one step and only if that name is still free.
    fn rename(&self, from: &str, to: &str, data: &[u8]) -> Result<Outcome, RemoteError> {
        let (from, path) = (self.file_path(from), self.file_path(to));
        // Old servers understand only whole addresses. A server that is hidden behind another one
        // may take its own address for a foreign one, and then understands only the path.
        let whole = format!("{}{path}", self.client.address().server());
        for destination in [whole, path] {
            let destination = HeaderValue::try_from(destination)
                .map_err(|_| RemoteError::BadName(to.to_string()))?;
            let headers = [
                ("destination", destination),
                ("overwrite", HeaderValue::from_static("F")),
            ];
            let step = |_| match self.send("MOVE", &from, &headers, None, 0)?.status {
                200 | 201 | 204 => Ok(Outcome::Done),
                412 => Ok(Outcome::Taken),
                status @ (401 | 423 | 429 | 500 | 503 | 504 | 507) => Err(self.refusal(status)),
                _ => Ok(Outcome::Unsupported),
            };
            let outcome = trouble::settle(step, || self.holds(to, data))?;
            if outcome != Outcome::Unsupported {
                return Ok(outcome);
            }
        }
        Ok(Outcome::Unsupported)
    }

    /// For servers that can't rename: upload right to the real name, but only if it is free.
    fn upload_directly(&self, name: &str, data: &[u8]) -> Result<Outcome, RemoteError> {
        let only_new = [("if-none-match", HeaderValue::from_static("*"))];
        let step = |broke_off: bool| {
            let trouble = match self.put(name, &only_new, data) {
                Ok(200 | 201 | 204) => return Ok(Outcome::Done),
                Ok(400 | 405 | 501) => return Ok(Outcome::Unsupported),
                // The first half of our own upload may be in the way.
                Ok(412) if broke_off && self.remove_half(name, data) => Trouble::passing(
                    RemoteError::Unreachable(format!("the upload to {} broke off", self.host())),
                ),
                Ok(412) => return Ok(Outcome::Taken),
                Ok(status) => self.refusal(status),
                Err(trouble) => trouble,
            };
            self.remove_half(name, data);
            Err(trouble)
        };
        trouble::settle(step, || self.holds(name, data))
    }

    /// Some servers keep what they got when an upload breaks off. Remove such a file, but only if
    /// it is really a beginning of ours.
    fn remove_half(&self, name: &str, data: &[u8]) -> bool {
        let is_half = self
            .download(name, data.len() as u64)
            .is_ok_and(|found| found.len() < data.len() && data.starts_with(&found));
        if is_half {
            self.forget(name);
        }
        is_half
    }

    /// Is exactly this content under that name?
    fn holds(&self, name: &str, data: &[u8]) -> bool {
        self.download(name, data.len() as u64)
            .is_ok_and(|found| found == data)
    }

    fn download(&self, name: &str, max: u64) -> Result<Vec<u8>, Trouble> {
        let answer = self.send("GET", &self.file_path(name), &[], None, max)?;
        match answer.status {
            200 => answer.read(name, max),
            404 | 410 => Err(RemoteError::NotFound(name.into()).into()),
            status => Err(self.refusal(status)),
        }
    }
}

impl Remote for WebDav {
    fn describe(&self) -> String {
        let address = self.client.address();
        let path: String = address.path.iter().map(|part| format!("/{part}")).collect();
        format!("web folder {}{path}", address.server())
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        names::collect(prefix, |folder| self.entries(folder))
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        check_name(name)?;
        trouble::patiently(|| self.download(name, max))
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        check_name(name)?;
        let taken = || RemoteError::AlreadyExists(name.into());
        let _turn = self.turns.wait(name);
        // Only saves an upload in vain. The last step makes sure of it.
        let path = self.file_path(name);
        if trouble::patiently(|| self.is_folder(&path))?.is_some() {
            return Err(taken());
        }
        let folder = names::split(name).0;
        let unfinished = trouble::patiently(|| self.upload(folder, data))?;
        let mut outcome = self.rename(&unfinished, name, data);
        if !matches!(outcome, Ok(Outcome::Done)) {
            self.forget(&unfinished);
        }
        if matches!(outcome, Ok(Outcome::Unsupported)) {
            outcome = self.upload_directly(name, data);
        }
        match outcome? {
            Outcome::Done => Ok(()),
            Outcome::Taken => Err(taken()),
            Outcome::Unsupported => Err(RemoteError::Other(format!(
                "{} can't save new files without the danger of replacing others, so it is not \
                 safe for your brain",
                self.host()
            ))),
        }
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        check_name(name)?;
        let path = self.file_path(name);
        trouble::patiently(|| {
            // Deleting a folder would delete everything in it.
            match self.is_folder(&path)? {
                None => return Ok(()),
                Some(false) => {}
                Some(true) => {
                    let error = format!("{name} is a folder, not a file");
                    return Err(RemoteError::Other(error).into());
                }
            }
            match self.send("DELETE", &path, &[], None, 0)?.status {
                200 | 202 | 204 | 404 | 410 => Ok(()),
                status => Err(self.refusal(status)),
            }
        })
    }
}

fn lock(set: &Mutex<HashSet<String>>) -> MutexGuard<'_, HashSet<String>> {
    set.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `["my files", "a"]` becomes `/my%20files/a`.
fn encode(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| format!("/{}", web::percent_encode(part)))
        .collect()
}

/// The header with the login. All memory used on the way is wiped, and so is the header itself
/// when it is no longer needed.
fn login(user: &str, password: &str) -> Result<Option<HeaderValue>, RemoteError> {
    if user.is_empty() && password.is_empty() {
        return Ok(None);
    }
    if user.is_empty() {
        return Err(RemoteError::Denied("the user name is missing".into()));
    }
    if password.is_empty() {
        return Err(RemoteError::Denied("the password is missing".into()));
    }
    if user.contains(':')
        || [user, password]
            .iter()
            .any(|t| t.contains(char::is_control))
    {
        return Err(RemoteError::Denied(
            "the user name or the password contains a character that is not possible here".into(),
        ));
    }
    // Enough room from the start, because a text that grows leaves copies behind.
    let mut plain = Zeroizing::new(String::with_capacity(user.len() + password.len() + 1));
    plain.push_str(user);
    plain.push(':');
    plain.push_str(password);
    let mut header = Zeroizing::new(String::with_capacity(16 + plain.len() / 3 * 4));
    header.push_str("Basic ");
    BASE64_STANDARD.encode_string(plain.as_bytes(), &mut header);
    let mut header = HeaderValue::from_maybe_shared(Bytes::from_owner(header))
        .map_err(|_| RemoteError::Denied("this login can't be used".into()))?;
    header.set_sensitive(true);
    Ok(Some(header))
}

/// What a server told about one folder.
struct Listing {
    items: Vec<Item>,
    /// The time on the server.
    now: Option<OffsetDateTime>,
}

#[derive(Debug, Default)]
struct Item {
    /// Folders and name, decoded.
    path: Vec<String>,
    props: Props,
    refused: bool,
}

#[derive(Debug, Default)]
struct Props {
    folder: bool,
    size: u64,
    changed: Option<OffsetDateTime>,
}

/// Read the answer to a question of [`WebDav::look`].
fn read_items(answer: &[u8]) -> Result<Vec<Item>, Malformed> {
    let mut items = Vec::new();
    let mut item = Item::default();
    // Properties come in groups, each with a status that says whether they mean anything.
    let mut props = Props::default();
    let mut props_refused = false;
    let mut is_list = false;
    xml::read(answer, |path, text| {
        if !path.iter().all(|tag| tag.dav) {
            return;
        }
        let path: Vec<&str> = path.iter().map(|tag| tag.name.as_str()).collect();
        let Some(("multistatus", inner)) = path.split_first().map(|(top, inner)| (*top, inner))
        else {
            return;
        };
        let text = text.trim();
        match inner {
            [] => is_list = true,
            ["response"] => {
                let item = mem::take(&mut item);
                if !item.refused {
                    items.push(item);
                }
            }
            ["response", "href"] => item.path = read_address(text),
            ["response", "status"] => item.refused = is_refusal(text),
            ["response", "propstat"] => {
                let props = mem::take(&mut props);
                if !mem::take(&mut props_refused) {
                    item.props.folder |= props.folder;
                    item.props.size = item.props.size.max(props.size);
                    item.props.changed = props.changed.or(item.props.changed);
                }
            }
            ["response", "propstat", "status"] => props_refused = is_refusal(text),
            ["response", "propstat", "prop", "resourcetype", "collection"] => props.folder = true,
            ["response", "propstat", "prop", "getlastmodified"] => props.changed = read_date(text),
            ["response", "propstat", "prop", "getcontentlength"] if !text.is_empty() => {
                // A size that can't be read is too large for everything.
                props.size = text.parse().unwrap_or(u64::MAX);
            }
            _ => {}
        }
    })?;
    if is_list { Ok(items) } else { Err(Malformed) }
}

/// The status line looks like `HTTP/1.1 200 OK`.
fn is_refusal(status: &str) -> bool {
    !status
        .split_whitespace()
        .nth(1)
        .is_some_and(|code| code.starts_with('2'))
}

fn read_date(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc2822).ok()
}

/// The decoded parts of an address in a list. Some servers write the whole address with the name
/// of the server, others only the path. Who the server says it is does not matter.
fn read_address(href: &str) -> Vec<String> {
    let path = match href.split_once("://") {
        Some((_, rest)) if !href.starts_with('/') => {
            rest.split_once('/').map_or("", |(_, path)| path)
        }
        _ => href,
    };
    path.split('/')
        .filter(|part| !part.is_empty())
        .map(web::percent_decode)
        .collect()
}

/// Pick what is directly inside `folder`. Nothing if the list is not about this folder, because
/// taking such a list for an empty folder would be dangerous.
fn directly_inside(items: Vec<Item>, folder: &[&str]) -> Option<Vec<(String, Props)>> {
    let folder: Vec<String> = folder.iter().map(|part| part.to_string()).collect();
    let is_about = |folder: &[String]| {
        let near = |item: &Item| {
            item.path
                .strip_prefix(folder)
                .is_some_and(|rest| rest.len() <= 1)
        };
        !items.is_empty() && items.iter().all(near)
    };
    let folder = if items.iter().any(|item| item.path == folder) || is_about(&folder) {
        folder
    } else {
        // A server behind another one can know the folder under a different path, and some write
        // accents in another way. Then it is the outermost folder, which holds all the others.
        let outermost = items
            .iter()
            .filter(|item| item.props.folder)
            .min_by_key(|item| item.path.len())?;
        let outermost = outermost.path.clone();
        if !is_about(&outermost) {
            return None;
        }
        outermost
    };
    let name = |item: Item| match item.path.strip_prefix(folder.as_slice()) {
        Some([name]) => Some((name.clone(), item.props)),
        _ => None,
    };
    Some(items.into_iter().filter_map(name).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(xml: &str, folder: &[&str]) -> Option<Vec<(String, bool, u64)>> {
        let items = read_items(xml.as_bytes()).unwrap();
        let mut found: Vec<_> = directly_inside(items, folder)?
            .into_iter()
            .map(|(name, props)| (name, props.folder, props.size))
            .collect();
        found.sort();
        Some(found)
    }

    fn expected() -> Option<Vec<(String, bool, u64)>> {
        Some(vec![
            ("mytopus.json".into(), false, 17),
            ("packs".into(), true, 0),
        ])
    }

    #[test]
    fn nextcloud() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns"><d:response><d:href>/remote.php/dav/files/anna/My%20Brain/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><d:getlastmodified>Sat, 26 Dec 2026 04:30:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:getcontentlength/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response><d:response><d:href>/remote.php/dav/files/anna/My%20Brain/packs/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><d:getlastmodified>Sat, 26 Dec 2026 04:30:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat><d:propstat><d:prop><d:getcontentlength/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response><d:response><d:href>/remote.php/dav/files/anna/My%20Brain/mytopus.json</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>17</d:getcontentlength><d:getlastmodified>Sat, 26 Dec 2026 04:30:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let folder = ["remote.php", "dav", "files", "anna", "My Brain"];
        assert_eq!(inside(xml, &folder), expected());
    }

    #[test]
    fn apache() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:">
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/dav/brain/</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype><D:collection/></lp1:resourcetype>
<lp1:getlastmodified>Sat, 26 Dec 2026 04:30:00 GMT</lp1:getlastmodified>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
<D:propstat>
<D:prop>
<ns0:getcontentlength/></D:prop>
<D:status>HTTP/1.1 404 Not Found</D:status>
</D:propstat>
</D:response>
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/dav/brain/packs/</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype><D:collection/></lp1:resourcetype>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
</D:response>
<D:response xmlns:lp1="DAV:" xmlns:lp2="http://apache.org/dav/props/">
<D:href>/dav/brain/mytopus.json</D:href>
<D:propstat>
<D:prop>
<lp1:resourcetype/>
<lp1:getcontentlength>17</lp1:getcontentlength>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
</D:response>
</D:multistatus>"#;
        assert_eq!(inside(xml, &["dav", "brain"]), expected());
    }

    /// A short list in which only the addresses differ.
    fn list(folder: &str, inner_folder: &str, file: &str) -> String {
        let response = |href: &str, kind: &str| {
            format!(
                "<response><href>{href}</href><propstat><prop>{kind}</prop>\
                 <status>HTTP/1.1 200 OK</status></propstat></response>"
            )
        };
        let is_folder = "<resourcetype><collection/></resourcetype>";
        let is_file = "<resourcetype/><getcontentlength>17</getcontentlength>";
        let mut all = String::new();
        for (href, kind) in [
            (folder, is_folder),
            (inner_folder, is_folder),
            (file, is_file),
        ] {
            if !href.is_empty() {
                all += &response(href, kind);
            }
        }
        format!(r#"<multistatus xmlns="DAV:">{all}</multistatus>"#)
    }

    #[test]
    fn addresses_in_every_style() {
        for (folder, inner, file) in [
            // Only paths, with and without a slash at the end.
            ("/dav/Zoë/", "/dav/Zoë/packs/", "/dav/Zoë/mytopus.json"),
            (
                "/dav/Zo%C3%AB",
                "/dav/Zo%c3%ab/packs",
                "/dav/Zo%C3%AB/mytopus%2Ejson",
            ),
            // Whole addresses, also with a name that is not the one we know.
            (
                "https://cloud.example.org/dav/Zo%C3%AB/",
                "https://cloud.example.org/dav/Zo%C3%AB/packs/",
                "https://cloud.example.org/dav/Zo%C3%AB/mytopus.json",
            ),
            (
                "http://10.0.0.7:8080/dav/Zoë/",
                "http://10.0.0.7:8080/dav/Zoë/packs/",
                "http://10.0.0.7:8080/dav/Zoë/mytopus.json",
            ),
            // The folder itself is left out.
            ("", "/dav/Zoë/packs/", "/dav/Zoë/mytopus.json"),
            // Behind another server, under a different path.
            (
                "/internal/7/",
                "/internal/7/packs/",
                "/internal/7/mytopus.json",
            ),
            ("/", "/packs/", "/mytopus.json"),
            // The accent as a separate character.
            (
                "/dav/Zoe\u{308}/",
                "/dav/Zoe\u{308}/packs/",
                "/dav/Zoe\u{308}/mytopus.json",
            ),
        ] {
            let xml = list(folder, inner, file);
            assert_eq!(inside(&xml, &["dav", "Zoë"]), expected(), "{folder}");
        }
        // The chosen folder is the top of the server.
        for top in ["/", "https://cloud.example.org", "/hidden/"] {
            let slash = top.trim_end_matches('/');
            let xml = list(
                top,
                &format!("{slash}/packs/"),
                &format!("{slash}/mytopus.json"),
            );
            assert_eq!(inside(&xml, &[]), expected(), "{top}");
        }
    }

    #[test]
    fn a_list_about_something_else_is_not_an_empty_folder() {
        for (folder, inner, file) in [
            ("/other/", "/dav/packs/", "/else/mytopus.json"),
            ("", "/other/packs/", "/other/mytopus.json"),
            ("", "", "/other/mytopus.json"),
            ("", "", ""),
        ] {
            let xml = list(folder, inner, file);
            assert_eq!(inside(&xml, &["dav"]), None, "{folder} {inner} {file}");
        }
    }

    #[test]
    fn only_what_is_directly_inside_counts() {
        let xml = r#"<D:multistatus xmlns:D="DAV:">
            <D:response><D:href>/dav/</D:href></D:response>
            <D:response><D:href>/dav/a.age</D:href></D:response>
            <D:response><D:href>/dav/packs/b.age</D:href></D:response>
            <D:response><D:href>/etc/passwd</D:href></D:response>
            <D:response><D:href>/dav/../c.age</D:href></D:response>
            <D:response><D:href>/davit</D:href></D:response>
            <D:response><D:href>/dav/x%2F..%2Fd.age</D:href></D:response>
            <D:response><D:href>/dav/gone.age</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>
        </D:multistatus>"#;
        let names: Vec<_> = inside(xml, &["dav"])
            .unwrap()
            .into_iter()
            .map(|(name, ..)| name)
            .collect();
        // The last one is refused later, because of its name.
        assert_eq!(names, ["a.age", "x/../d.age"]);
    }

    #[test]
    fn properties_that_do_not_apply_are_ignored() {
        let item = |inner: &str| {
            let xml = format!(
                r#"<m:multistatus xmlns:m="DAV:" xmlns:x="other"><m:response><m:href>/a</m:href>{inner}</m:response></m:multistatus>"#
            );
            read_items(xml.as_bytes()).unwrap().remove(0).props
        };
        let refused = item(
            "<m:propstat><m:prop><m:resourcetype><m:collection/></m:resourcetype>\
             <m:getcontentlength>5</m:getcontentlength></m:prop>\
             <m:status>HTTP/1.1 403 Forbidden</m:status></m:propstat>",
        );
        assert!(!refused.folder && refused.size == 0);
        let foreign = item(
            "<m:propstat><m:prop><x:getcontentlength>5</x:getcontentlength>\
             <m:resourcetype><x:collection/></m:resourcetype></m:prop>\
             <m:status>HTTP/1.1 200 OK</m:status></m:propstat>",
        );
        assert!(!foreign.folder && foreign.size == 0);
        for (size, expected) in [
            ("5", 5),
            (" 5 ", 5),
            ("", 0),
            ("-1", u64::MAX),
            ("99999999999999999999999", u64::MAX),
            ("5 MB", u64::MAX),
        ] {
            let props = item(&format!(
                "<m:propstat><m:prop><m:getcontentlength>{size}</m:getcontentlength></m:prop>\
                 <m:status>HTTP/1.1 200 OK</m:status></m:propstat>"
            ));
            assert_eq!(props.size, expected, "{size:?}");
        }
    }

    #[test]
    fn other_documents_are_refused() {
        for xml in [
            "",
            "<html><body>Please log in</body></html>",
            r#"<multistatus xmlns="other"/>"#,
            r#"<error xmlns="DAV:"/>"#,
            r#"<multistatus xmlns="DAV:"><response>"#,
        ] {
            assert!(read_items(xml.as_bytes()).is_err(), "{xml}");
        }
    }

    #[test]
    fn dates() {
        let date = |text| read_date(text).map(OffsetDateTime::unix_timestamp);
        assert_eq!(date("Sat, 26 Dec 2026 04:30:00 GMT"), Some(1_798_259_400));
        for bad in [
            "",
            "yesterday",
            "Sat, 99 Dec 2026 04:30:00 GMT",
            "2026-12-26",
        ] {
            assert_eq!(date(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_login_is_hidden() {
        let header = login("anna", "päss word").unwrap().unwrap();
        assert_eq!(header.as_bytes(), b"Basic YW5uYTpww6RzcyB3b3Jk");
        assert_eq!(format!("{header:?}"), "Sensitive");
        assert!(login("", "").unwrap().is_none());
        for (user, password) in [
            ("anna", ""),
            ("", "secret"),
            ("an:na", "secret"),
            ("anna\r\nX: y", "secret"),
            ("anna", "sec\nret"),
        ] {
            let error = login(user, password).unwrap_err();
            assert!(matches!(error, RemoteError::Denied(_)));
            assert!(!error.to_string().contains("sec"), "{error}");
        }
    }
}
