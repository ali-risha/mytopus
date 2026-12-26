//! Stored contents, apart from the signed changes, so that they can really be erased.
//!
//! Every content has its own 32 random bytes in front (the salt) and is named by the SHA-256 of
//! both. After erasing it, the name that stays in the log says nothing about what it was, not
//! even to someone who guesses the text.
//!
//! Short texts live together in one file, because thousands of tiny files are slow to open.
//! Larger contents get a file of their own.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};

use crate::body::Body;
use crate::files;
use crate::ids::{Digest, hex, random_bytes, unhex};
use crate::state::Contents;

/// Largest single content, for example one file of a skill.
pub const MAX_BLOB: usize = 8 << 20;
/// Texts up to this size share one file.
const SMALL: usize = 16 << 10;
/// When the shared file is so large, further texts get files of their own. Every Mytopus program
/// keeps it in its memory, and a stolen computer could send very many texts.
const SHARED_FULL: u64 = 256 << 20;
/// Largest part of a file that is read at once.
const MAX_LINES: u64 = 1 << 30;

/// One content with its salt.
#[derive(Clone, PartialEq, Eq)]
pub struct Blob {
    pub salt: [u8; 32],
    pub data: Vec<u8>,
}

impl Blob {
    pub fn new(data: Vec<u8>) -> Self {
        Self {
            salt: random_bytes(),
            data,
        }
    }

    pub fn digest(&self) -> Digest {
        Digest::of(&self.salt, &self.data)
    }

    /// One line of JSON, for the shared file and for packs. Text stays readable, unless base64 is
    /// shorter: a file full of zeros counts as text, too, and would take six times its size.
    pub fn to_line(&self) -> String {
        let text = std::str::from_utf8(&self.data).ok();
        let max = self.data.len().div_ceil(3) * 4;
        let (text, base64) = match text.filter(|text| json_len(text) <= max) {
            Some(text) => (Some(text.to_owned()), None),
            None => (None, Some(BASE64_STANDARD.encode(&self.data))),
        };
        serde_json::to_string(&Line {
            blob: self.digest(),
            salt: hex(&self.salt),
            text,
            base64,
        })
        .expect("a content can always be written as JSON")
    }

    /// Read a line and check that the content fits its name.
    pub fn from_line(line: &str) -> Option<(Digest, Self)> {
        let line: Line = serde_json::from_str(line).ok()?;
        let data = match (line.text, line.base64) {
            (Some(text), None) => text.into_bytes(),
            (None, Some(base64)) => BASE64_STANDARD.decode(base64).ok()?,
            _ => return None,
        };
        let blob = Self {
            salt: unhex(&line.salt)?,
            data,
        };
        (blob.data.len() <= MAX_BLOB && blob.digest() == line.blob).then_some((line.blob, blob))
    }

    /// Read a file of its own: the salt, then the content.
    fn from_file(data: &[u8]) -> Option<Self> {
        let (salt, data) = data.split_first_chunk()?;
        Some(Self {
            salt: *salt,
            data: data.to_vec(),
        })
    }
}

impl std::fmt::Debug for Blob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Blob({} bytes)", self.data.len())
    }
}

/// How long a text is as a JSON string.
fn json_len(text: &str) -> usize {
    let len = |byte| match byte {
        b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
        0..=0x1f => 6,
        _ => 1,
    };
    text.bytes().map(len).sum()
}

#[derive(Serialize, Deserialize)]
struct Line {
    blob: Digest,
    salt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base64: Option<String>,
}

/// All contents on this computer.
pub struct Blobs {
    dir: PathBuf,
    /// The shared file is `small-<number>.jsonl`. Erasing writes a new one with the next number,
    /// which tells other running programs to read it again.
    number: u64,
    /// How many bytes of the shared file were read.
    read: u64,
    /// The shared file has damaged lines.
    has_junk: bool,
    small: HashMap<Digest, Blob>,
    /// The names in the folders with files of their own, as far as somebody has asked for a content
    /// there since the last [`Self::refresh`]. A stolen computer can save very many entries without
    /// their texts. Looking for each of them on the disk takes minutes, every time.
    folders: Mutex<HashMap<String, HashSet<String>>>,
    bodies: Mutex<HashMap<Digest, Option<Arc<Body>>>>,
}

impl Blobs {
    pub fn open(dir: &Path) -> io::Result<Self> {
        files::private_dir(dir)?;
        let mut blobs = Self {
            dir: dir.to_owned(),
            number: 0,
            read: 0,
            has_junk: false,
            small: HashMap::new(),
            folders: Mutex::default(),
            bodies: Mutex::default(),
        };
        blobs.refresh()?;
        Ok(blobs)
    }

    fn small_file(&self, number: u64) -> PathBuf {
        self.dir.join(format!("small-{number}.jsonl"))
    }

    fn numbers(&self) -> io::Result<Vec<u64>> {
        let mut numbers = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            let number: Option<u64> = name.to_str().and_then(|n| {
                n.strip_prefix("small-")?
                    .strip_suffix(".jsonl")?
                    .parse()
                    .ok()
            });
            numbers.extend(number);
        }
        numbers.sort_unstable();
        Ok(numbers)
    }

    /// Read what other running Mytopus programs added in the meantime.
    pub fn refresh(&mut self) -> io::Result<()> {
        self.folders().clear();
        let newest = self.numbers()?.last().copied().unwrap_or(0);
        if newest != self.number {
            self.number = newest;
            self.read = 0;
            self.has_junk = false;
            self.small.clear();
            self.cache().clear();
        }
        let Some((lines, end)) = read_new_lines(&self.small_file(self.number), self.read)? else {
            return Ok(());
        };
        self.read = end;
        for line in lines.split(|byte| *byte == b'\n').filter(|l| !l.is_empty()) {
            // A damaged line is left out. Its content then counts as missing, and the next sync
            // gets it from the storage.
            match std::str::from_utf8(line).ok().and_then(Blob::from_line) {
                Some((digest, blob)) => {
                    self.small.insert(digest, blob);
                }
                None => self.has_junk = true,
            }
        }
        Ok(())
    }

    fn own_file(&self, digest: &Digest) -> PathBuf {
        let (folder, name) = digest.as_str().split_at(2);
        self.dir.join(folder).join(name)
    }

    /// Whether there can be a file for a content. If another program has written it since the last
    /// [`Self::refresh`], it is only found after the next one, like the texts in the shared file.
    fn is_listed(&self, digest: &Digest) -> bool {
        let (folder, name) = digest.as_str().split_at(2);
        let mut folders = self.folders();
        let names = match folders.entry(folder.to_owned()) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => match names_in(&self.dir.join(folder)) {
                Ok(names) => new.insert(names),
                // Then only the file itself can tell.
                Err(_) => return true,
            },
        };
        names.contains(name)
    }

    /// Whether a content is here. One that somebody found to be damaged counts as missing, so that
    /// the next sync gets it from the storage.
    pub fn has(&self, digest: &Digest) -> bool {
        if self.small.contains_key(digest) {
            return true;
        }
        let file = self.own_file(digest);
        self.is_listed(digest) && file.is_file() && !damage_note(&file).is_file()
    }

    /// Read a content. `None` if it is missing or damaged.
    pub fn get(&self, digest: &Digest) -> io::Result<Option<Blob>> {
        if let Some(blob) = self.small.get(digest) {
            return Ok(Some(blob.clone()));
        }
        let file = self.own_file(digest);
        let blob = match files::read(&file, MAX_BLOB as u64 + 32) {
            Ok(None) => return Ok(None),
            Ok(Some(data)) => Blob::from_file(&data).filter(|blob| blob.digest() == *digest),
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => None,
            Err(e) => return Err(e),
        };
        // An empty file next to it tells all other programs. If it can't be written, the next one
        // that reads the content tries again.
        let _ = match blob {
            Some(_) => files::remove(&damage_note(&file)),
            None => files::replace(&damage_note(&file), b""),
        };
        Ok(blob)
    }

    /// Store contents. They are safely on the disk when this returns. The caller must hold the
    /// brain's lock and must have called [`Self::refresh`].
    pub fn add(&mut self, new: Vec<Blob>) -> io::Result<()> {
        let mut lines = String::new();
        let mut small = Vec::new();
        for blob in new {
            let digest = blob.digest();
            if self.has(&digest) {
                continue;
            }
            let has_room = self.read + (lines.len() as u64) < SHARED_FULL;
            if has_room && blob.data.len() <= SMALL && std::str::from_utf8(&blob.data).is_ok() {
                lines.push_str(&blob.to_line());
                lines.push('\n');
                small.push((digest, blob));
            } else {
                let file = self.own_file(&digest);
                files::replace(&file, &[blob.salt.as_slice(), &blob.data].concat())?;
                files::remove(&damage_note(&file))?;
                let (folder, name) = digest.as_str().split_at(2);
                if let Some(names) = self.folders().get_mut(folder) {
                    names.insert(name.to_owned());
                }
            }
        }
        if !lines.is_empty() {
            let path = self.small_file(self.number);
            files::append_lines(&path, &lines)?;
            self.read = fs::metadata(&path)?.len();
            let mut cache = self.bodies.lock().unwrap_or_else(PoisonError::into_inner);
            for (digest, blob) in small {
                cache.remove(&digest);
                self.small.insert(digest, blob);
            }
        }
        Ok(())
    }

    /// Delete contents for good, also damaged ones. Returns whether there was anything to delete.
    /// The caller must hold the brain's lock.
    pub fn erase(&mut self, digests: &BTreeSet<Digest>) -> io::Result<bool> {
        let mut found = false;
        for digest in digests {
            let file = self.own_file(digest);
            if file.is_file() {
                files::remove(&file)?;
                files::remove(&damage_note(&file))?;
                found = true;
            }
        }
        // Nobody can say what is in a damaged line, so it could be one of these contents.
        let may_be_junk = self.has_junk && !digests.is_empty();
        if may_be_junk || digests.iter().any(|d| self.small.contains_key(d)) {
            found = true;
            self.small.retain(|digest, _| !digests.contains(digest));
            let lines: String = self.small.values().map(|b| b.to_line() + "\n").collect();
            let next = self.number + 1;
            files::replace(&self.small_file(next), lines.as_bytes())?;
            for old in self.numbers()?.into_iter().filter(|n| *n < next) {
                files::remove(&self.small_file(old))?;
            }
            self.number = next;
            self.read = lines.len() as u64;
            self.has_junk = false;
        }
        if found {
            self.cache().clear();
        }
        Ok(found)
    }

    fn cache(&self) -> MutexGuard<'_, HashMap<Digest, Option<Arc<Body>>>> {
        self.bodies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn folders(&self) -> MutexGuard<'_, HashMap<String, HashSet<String>>> {
        self.folders.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Contents for Blobs {
    fn body(&self, digest: &Digest) -> Option<Arc<Body>> {
        if let Some(known) = self.cache().get(digest) {
            return known.clone();
        }
        if !self.small.contains_key(digest) && !self.is_listed(digest) {
            return None;
        }
        let blob = self.get(digest).ok()??;
        let body = serde_json::from_slice(&blob.data).ok().map(Arc::new);
        self.cache().insert(digest.clone(), body.clone());
        body
    }
}

/// The empty file that says that a content is damaged.
fn damage_note(file: &Path) -> PathBuf {
    file.with_extension("damaged")
}

/// The names of the files in a folder. One that does not exist has none.
fn names_in(dir: &Path) -> io::Result<HashSet<String>> {
    let files = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(HashSet::new()),
        Err(e) => return Err(e),
    };
    let mut names = HashSet::new();
    for file in files {
        names.extend(file?.file_name().into_string());
    }
    Ok(names)
}

/// Read the complete lines that were added to a file after position `from`. Returns them with
/// the position after the last line break, or `None` if there is nothing new.
pub(crate) fn read_new_lines(path: &Path, from: u64) -> io::Result<Option<(Vec<u8>, u64)>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = file.metadata()?.len();
    if len <= from {
        return Ok(None);
    }
    if len - from > MAX_LINES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    file.seek(SeekFrom::Start(from))?;
    let mut lines = Vec::with_capacity((len - from) as usize);
    file.take(MAX_LINES).read_to_end(&mut lines)?;
    let Some(end) = lines.iter().rposition(|b| *b == b'\n') else {
        return Ok(None);
    };
    lines.truncate(end + 1);
    let end = from + lines.len() as u64;
    Ok(Some((lines, end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_get_and_share_between_programs() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (
            Blobs::open(dir.path()).unwrap(),
            Blobs::open(dir.path()).unwrap(),
        );
        let blobs = vec![
            Blob::new(b"short".to_vec()),
            Blob::new("مرحبا".as_bytes().to_vec()),
            Blob::new(vec![0xff; 10]),
            Blob::new(vec![b'x'; SMALL + 1]),
            Blob::new(Vec::new()),
        ];
        a.add(blobs.clone()).unwrap();
        a.add(blobs.clone()).unwrap();
        b.refresh().unwrap();
        for blob in &blobs {
            for store in [&a, &b, &Blobs::open(dir.path()).unwrap()] {
                assert!(store.has(&blob.digest()));
                assert_eq!(store.get(&blob.digest()).unwrap().as_ref(), Some(blob));
            }
        }
        assert!(!a.has(&Blob::new(b"short".to_vec()).digest()));
    }

    /// Otherwise a pack could become larger than what the others read of it.
    #[test]
    fn lines_are_not_much_longer_than_their_content() {
        let zeros = vec![0; MAX_BLOB];
        let quotes = vec![b'"'; 3000];
        for data in [zeros, quotes, vec![1; 3000], vec![0xff; 3000], Vec::new()] {
            let blob = Blob::new(data);
            let line = blob.to_line();
            assert!(line.len() <= blob.data.len() * 4 / 3 + 200);
            assert!(Blob::from_line(&line) == Some((blob.digest(), blob)));
        }
        let text = Blob::new(b"{\"text\":\"A person can read this.\\n\"}".to_vec());
        assert!(text.to_line().contains("A person can read this."));
        for byte in 0..=0x7f {
            let text = char::from(byte).to_string();
            let json = serde_json::to_string(&text).unwrap();
            assert_eq!(json_len(&text), json.len() - 2, "{byte}");
        }
    }

    #[test]
    fn erased_contents_leave_no_trace() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Blobs::open(dir.path()).unwrap();
        let keep = Blob::new(b"keep this".to_vec());
        let secret = Blob::new(b"SECRET-WORD".to_vec());
        let large = Blob::new([b"SECRET-WORD".as_slice(), &vec![b'y'; SMALL]].concat());
        a.add(vec![keep.clone(), secret.clone(), large.clone()])
            .unwrap();
        let mut b = Blobs::open(dir.path()).unwrap();
        let gone = BTreeSet::from([secret.digest(), large.digest()]);
        assert!(a.erase(&gone).unwrap());
        assert!(!a.erase(&gone).unwrap());
        b.refresh().unwrap();
        for store in [&a, &b] {
            assert!(!store.has(&secret.digest()) && !store.has(&large.digest()));
            assert!(store.has(&keep.digest()));
        }
        for entry in walk(dir.path()) {
            let text = fs::read(&entry).unwrap();
            assert!(
                !String::from_utf8_lossy(&text).contains("SECRET-WORD"),
                "{entry:?}"
            );
        }
        a.add(vec![Blob::new(b"later".to_vec())]).unwrap();
        b.refresh().unwrap();
        assert_eq!(b.small.len(), 2);
    }

    #[test]
    fn damaged_lines_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Blobs::open(dir.path()).unwrap();
        let (one, two) = (Blob::new(b"one".to_vec()), Blob::new(b"two".to_vec()));
        a.add(vec![one.clone(), two.clone()]).unwrap();
        let path = dir.path().join("small-0.jsonl");
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("\"one\"", "\"0ne\"");
        fs::write(&path, text).unwrap();
        let mut b = Blobs::open(dir.path()).unwrap();
        assert!(!b.has(&one.digest()));
        assert!(b.has(&two.digest()));
        b.add(vec![one.clone()]).unwrap();
        assert!(Blobs::open(dir.path()).unwrap().has(&one.digest()));

        // One byte that is no text must not make all the others unreadable.
        let mut bytes = fs::read(&path).unwrap();
        let place = bytes.windows(5).position(|part| part == b"\"two\"");
        bytes[place.unwrap() + 1] = 0xff;
        fs::write(&path, bytes).unwrap();
        let mut c = Blobs::open(dir.path()).unwrap();
        assert!(c.has(&one.digest()) && !c.has(&two.digest()));
        // What is left of the damaged lines goes with the next content that is erased.
        assert!(c.erase(&BTreeSet::from([two.digest()])).unwrap());
        let [left] = &walk(dir.path())[..] else {
            panic!("only one file should be left");
        };
        assert_eq!(fs::read_to_string(left).unwrap(), one.to_line() + "\n");
    }

    #[test]
    fn a_damaged_file_counts_as_missing_until_it_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Blobs::open(dir.path()).unwrap();
        let large = Blob::new(vec![b'x'; SMALL + 1]);
        let id = large.digest();
        a.add(vec![large.clone()]).unwrap();
        let other = Blobs::open(dir.path()).unwrap();
        let file = a.own_file(&id);
        let good = fs::read(&file).unwrap();
        let mut changed = good.clone();
        changed[100] ^= 1;
        let too_long = [good.clone(), vec![0; MAX_BLOB]].concat();
        for bad in [
            &changed,
            &good[..good.len() / 2],
            &good[..10],
            b"",
            &too_long,
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(a.get(&id).unwrap(), None);
            // Another program finds out without reading the file.
            assert!(!a.has(&id) && !other.has(&id));
            a.add(vec![large.clone()]).unwrap();
            assert!(a.has(&id) && other.has(&id));
            assert_eq!(other.get(&id).unwrap().as_ref(), Some(&large));
        }
        // The disk could not be read for a moment. Then the content was never lost.
        fs::write(&file, b"").unwrap();
        assert_eq!(a.get(&id).unwrap(), None);
        fs::write(&file, &good).unwrap();
        assert_eq!(a.get(&id).unwrap().as_ref(), Some(&large));
        assert!(other.has(&id));
        // Erasing takes a damaged content as well.
        fs::write(&file, &changed).unwrap();
        assert_eq!(a.get(&id).unwrap(), None);
        assert!(a.erase(&BTreeSet::from([id])).unwrap());
        assert_eq!(walk(dir.path()), Vec::<PathBuf>::new());
    }

    /// Whoever asks for thousands of missing contents only has to look into each folder once.
    #[test]
    fn a_missing_content_is_looked_for_once() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (
            Blobs::open(dir.path()).unwrap(),
            Blobs::open(dir.path()).unwrap(),
        );
        let text = "x".repeat(SMALL + 1);
        let body = Body {
            text: text.clone(),
            ..Body::default()
        };
        let blob = Blob::new(serde_json::to_vec(&body).unwrap());
        let id = blob.digest();
        let found =
            |blobs: &Blobs| blobs.has(&id) && blobs.body(&id).is_some_and(|b| b.text == text);
        assert!(!found(&a) && !found(&b));
        a.add(vec![blob.clone(), blob.clone()]).unwrap();
        assert!(found(&a));
        // This one has looked before. But if somebody wants to have the content itself, it is there.
        assert!(!b.has(&id) && b.body(&id).is_none());
        assert_eq!(b.get(&id).unwrap(), Some(blob));
        b.refresh().unwrap();
        assert!(found(&b));
        // A file that is gone is noticed at once, also without looking into the folder again.
        assert!(a.erase(&BTreeSet::from([id.clone()])).unwrap());
        assert!(!a.has(&id) && a.body(&id).is_none() && !b.has(&id));
    }

    #[test]
    fn a_full_shared_file_does_not_grow_any_more() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Blobs::open(dir.path()).unwrap();
        a.read = SHARED_FULL;
        let text = Blob::new(b"text".to_vec());
        a.add(vec![text.clone()]).unwrap();
        assert!(!a.small_file(0).exists());
        let b = Blobs::open(dir.path()).unwrap();
        assert_eq!(b.get(&text.digest()).unwrap(), Some(text));
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(walk(&path));
            } else {
                found.push(path);
            }
        }
        found
    }
}
