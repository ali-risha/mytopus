//! Finds chat files. Links are never followed, neither for listing nor for reading, so that
//! nothing in an agent's folder can lead Mytopus to files elsewhere.

use std::collections::btree_map::Entry as Place;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Read};
use std::panic::resume_unwind;
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::{AgentError, ChatRef};

/// Most entries that are looked at in one folder.
const MOST_ENTRIES: usize = 200_000;
/// Longest id of a chat, in characters. Real ones have about 40.
const LONGEST_SESSION: usize = 200;
/// Most threads that look at files at the same time.
const MOST_THREADS: usize = 8;

/// Something in a folder.
#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_folder: bool,
}

/// What is in a folder below an agent's folder. A folder that can't be read has nothing in it,
/// because one bad folder must not hide all other chats.
pub fn entries(folder: &Path) -> Vec<Entry> {
    match fs::symlink_metadata(folder) {
        Ok(data) if data.is_dir() => read_folder(folder).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn read_folder(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)?.take(MOST_ENTRIES) {
        let Ok(entry) = entry else { continue };
        let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
            continue;
        };
        if kind.is_file() || kind.is_dir() {
            entries.push(Entry {
                name,
                path: entry.path(),
                is_folder: kind.is_dir(),
            });
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// The folders among the entries.
pub fn folders(entries: Vec<Entry>) -> impl Iterator<Item = Entry> {
    entries.into_iter().filter(|entry| entry.is_folder)
}

/// A folder below an agent's folder, one name at a time, without going through a link. If the
/// agent's folder itself is a link, the person is told, instead of just seeing no chats.
pub fn below(base: &Path, names: &[&str]) -> Result<Option<PathBuf>, AgentError> {
    match fs::symlink_metadata(base) {
        Ok(data) if data.file_type().is_symlink() => return Err(AgentError::Link(base.into())),
        Ok(_) => {}
        Err(e) if is_missing(&e) => return Ok(None),
        Err(e) => return Err(io_error(base, e)),
    }
    let mut folder = base.to_path_buf();
    for name in names {
        folder.push(name);
        match fs::symlink_metadata(&folder) {
            Ok(data) if data.is_dir() => {}
            _ => return Ok(None),
        }
    }
    Ok(Some(folder))
}

/// Puts together the chats from several places, the most important place first. If a chat is in
/// more than one, only the first one counts. A place that can't be read must not hide the chats
/// in the others, so its error only counts if there is no chat at all.
pub fn gather(
    places: impl IntoIterator<Item = Result<Vec<ChatRef>, AgentError>>,
) -> Result<Vec<ChatRef>, AgentError> {
    let mut chats: Vec<ChatRef> = Vec::new();
    let mut seen = HashSet::new();
    let mut first_error = None;
    for place in places {
        match place {
            Ok(mut found) => {
                found.retain(|chat| seen.insert(chat.session.clone()));
                chats.extend(found);
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    match first_error {
        Some(error) if chats.is_empty() => Err(error),
        _ => Ok(chats),
    }
}

/// Keeps only the newest file of each chat. An agent can have several, for example because the
/// person went on with a chat in another folder.
pub fn newest(chats: Vec<ChatRef>) -> Vec<ChatRef> {
    let mut newest: BTreeMap<String, ChatRef> = BTreeMap::new();
    for chat in chats {
        match newest.entry(chat.session.clone()) {
            Place::Vacant(place) => {
                place.insert(chat);
            }
            Place::Occupied(mut place) => {
                if changed(&place.get().path) < changed(&chat.path) {
                    place.insert(chat);
                }
            }
        }
    }
    newest.into_values().collect()
}

/// Looks for something in many places, usually one per chat, and returns what is there in the same
/// order. Each look asks the disk a few times, and a virus scanner may check each file first. With
/// thousands of chats that would take far too long one after the other, so several threads share
/// the work.
pub fn find<T: Sync, R: Send>(places: &[T], look: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
    let threads = thread::available_parallelism().map_or(1, usize::from);
    let share = places.len().div_ceil(threads.min(MOST_THREADS)).max(1);
    let look = &|share: &[T]| share.iter().filter_map(&look).collect::<Vec<R>>();
    thread::scope(|scope| {
        let start = |share| {
            let thread = thread::Builder::new().spawn_scoped(scope, move || look(share));
            (share, thread)
        };
        // All of them have to be started before the first one is waited for.
        let threads: Vec<_> = places.chunks(share).map(start).collect();
        let found = threads
            .into_iter()
            .flat_map(|(share, thread)| match thread {
                Ok(thread) => thread.join().unwrap_or_else(|panic| resume_unwind(panic)),
                // The computer can't start one more thread.
                Err(_) => look(share),
            });
        found.collect()
    })
}

/// A chat that has a file of its own, or nothing if that file is empty or the name can't be right.
pub fn chat(session: &str, path: &Path) -> Option<ChatRef> {
    if !is_session(session) {
        return None;
    }
    Some(ChatRef {
        session: session.to_string(),
        path: path.to_path_buf(),
        stamp: stamp(path)?,
    })
}

/// Changes whenever the file changed: its size and the time of its last change. `None` if it is
/// not a normal file, or empty.
pub fn stamp(path: &Path) -> Option<String> {
    // Asking for the file itself, because the folder's list can be out of date on Windows while
    // the agent has the file open.
    let data = fs::symlink_metadata(path).ok()?;
    (data.is_file() && data.len() > 0).then(|| stamp_of(&data))
}

/// When a file was changed last.
pub fn changed(path: &Path) -> Option<SystemTime> {
    fs::symlink_metadata(path).ok()?.modified().ok()
}

/// The same as [`stamp`] for a file that was just looked at.
pub fn stamp_of(data: &Metadata) -> String {
    let changed = data
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    format!("{}-{changed}", data.len())
}

/// A short text that is the same for the same bytes, on every computer and in every version.
pub fn fingerprint(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Opens a chat file for reading. It must be a normal file inside the agent's folder `base`, and
/// no part of the way there may be a link.
pub fn open(base: &Path, path: &Path) -> Result<File, AgentError> {
    check(base, path)?;
    File::open(path).map_err(|e| io_error(path, e))
}

/// Checks a file as [`open`] does, without opening it.
pub fn check(base: &Path, path: &Path) -> Result<(), AgentError> {
    check_way(base, path)?;
    check_file(path).map(|_| ())
}

/// Checks the way from the agent's folder `base` to a file, but not the file itself.
pub fn check_way(base: &Path, path: &Path) -> Result<(), AgentError> {
    let outside = || unknown(path, "it is not in the agent's folder");
    let way = path.strip_prefix(base).map_err(|_| outside())?;
    let mut folder = base.to_path_buf();
    for part in way.components() {
        let Component::Normal(name) = part else {
            return Err(outside());
        };
        look(&folder)?;
        folder.push(name);
    }
    Ok(())
}

/// Checks that something is a normal file, and not a link to one.
pub fn check_file(path: &Path) -> Result<Metadata, AgentError> {
    let data = look(path)?;
    if !data.is_file() {
        return Err(unknown(path, "it is not a file"));
    }
    Ok(data)
}

fn look(path: &Path) -> Result<Metadata, AgentError> {
    let data = fs::symlink_metadata(path).map_err(|e| io_error(path, e))?;
    if data.file_type().is_symlink() {
        return Err(AgentError::Link(path.to_path_buf()));
    }
    Ok(data)
}

/// Reads a small file, such as a title list, or nothing if it is missing, too large or a link.
pub fn read_small(base: &Path, path: &Path, most: u64) -> Option<Vec<u8>> {
    let mut content = Vec::new();
    // Its size could still change, so the file itself has to end in time.
    let mut file = open(base, path).ok()?.take(most + 1);
    file.read_to_end(&mut content).ok()?;
    (content.len() as u64 <= most).then_some(content)
}

/// The folder that an address such as `file:///C:/Users/Ana%20M` stands for. Anything else stays
/// as it is.
pub fn folder_of(address: &str) -> String {
    let Some(path) = address.strip_prefix("file://") else {
        return address.to_string();
    };
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let [first, after @ ..] = rest {
        let code = match rest {
            [b'%', a, b, ..] => std::str::from_utf8(&[*a, *b])
                .ok()
                .and_then(|code| u8::from_str_radix(code, 16).ok()),
            _ => None,
        };
        bytes.push(code.unwrap_or(*first));
        rest = match code {
            Some(_) => after.get(2..).unwrap_or_default(),
            None => after,
        };
    }
    let path = String::from_utf8_lossy(&bytes).into_owned();
    match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => {
            path.trim_start_matches('/').replace('/', "\\")
        }
        _ => path,
    }
}

/// Whether a text can be the id of a chat.
pub fn is_session(id: &str) -> bool {
    !id.trim().is_empty()
        && id.chars().count() <= LONGEST_SESSION
        && !id.chars().any(char::is_control)
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

pub fn unknown(path: &Path, why: &str) -> AgentError {
    AgentError::Unknown {
        path: path.to_path_buf(),
        why: why.to_string(),
    }
}

pub fn io_error(path: &Path, source: io::Error) -> AgentError {
    AgentError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a link to a folder. Windows only allows that to some accounts, so a junction is
    /// used there, which every account may create.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    #[test]
    fn links_are_never_followed() {
        let folder = tempfile::tempdir().unwrap();
        let (base, outside) = (folder.path().join("base"), folder.path().join("outside"));
        fs::create_dir_all(base.join("real")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("chat.jsonl"), "{}").unwrap();
        fs::write(base.join("real/chat.jsonl"), "{}").unwrap();
        link_folder(&outside, &base.join("link"));

        let names: Vec<String> = entries(&base).into_iter().map(|entry| entry.name).collect();
        assert_eq!(names, ["real"]);
        assert!(entries(&base.join("link")).is_empty());
        assert_eq!(below(&base, &["link"]).unwrap(), None);
        assert!(open(&base, &base.join("real/chat.jsonl")).is_ok());
        let error = open(&base, &base.join("link/chat.jsonl")).unwrap_err();
        assert!(matches!(error, AgentError::Link(path) if path == base.join("link")));

        let linked_base = folder.path().join("linked base");
        link_folder(&base, &linked_base);
        assert!(matches!(
            below(&linked_base, &["real"]),
            Err(AgentError::Link(_))
        ));
        assert!(open(&linked_base, &linked_base.join("real/chat.jsonl")).is_err());
    }

    #[test]
    fn only_files_inside_the_folder_can_be_opened() {
        let folder = tempfile::tempdir().unwrap();
        let base = folder.path().join("base");
        fs::create_dir_all(base.join("sub")).unwrap();
        fs::write(folder.path().join("other.txt"), "x").unwrap();
        for path in [
            folder.path().join("other.txt"),
            base.join("sub").join("..").join("..").join("other.txt"),
            base.join("sub"),
        ] {
            assert!(
                matches!(open(&base, &path), Err(AgentError::Unknown { .. })),
                "{path:?}"
            );
        }
        assert!(matches!(
            open(&base, &base.join("gone")),
            Err(AgentError::Io { .. })
        ));
    }

    #[test]
    fn missing_folders_are_empty() {
        let folder = tempfile::tempdir().unwrap();
        assert!(entries(&folder.path().join("none")).is_empty());
        assert_eq!(below(&folder.path().join("none"), &["a"]).unwrap(), None);
        fs::write(folder.path().join("file"), "x").unwrap();
        assert!(entries(&folder.path().join("file")).is_empty());
        assert!(entries(&folder.path().join("file/below")).is_empty());
        assert_eq!(below(&folder.path().join("file"), &["a"]).unwrap(), None);
        assert_eq!(below(folder.path(), &["file"]).unwrap(), None);
    }

    fn made_up(session: &str, path: impl Into<PathBuf>) -> ChatRef {
        ChatRef {
            session: session.to_string(),
            path: path.into(),
            stamp: String::new(),
        }
    }

    #[test]
    fn a_bad_place_does_not_hide_the_others() {
        let chat = || made_up("a", "1");
        let bad = |why| Err(unknown(Path::new("x"), why));
        assert_eq!(gather([bad("1"), Ok(vec![chat()])]).unwrap(), [chat()]);
        let error = gather([Ok(Vec::new()), bad("first"), bad("second")]).unwrap_err();
        assert!(error.to_string().contains("first"));
        assert_eq!(gather([]).unwrap(), []);
    }

    #[test]
    fn a_chat_in_two_places_is_listed_once() {
        let first = [made_up("a", "1"), made_up("b", "1")];
        let second = [made_up("c", "2"), made_up("a", "2")];
        let found = gather([Ok(first.to_vec()), Ok(second.to_vec())]).unwrap();
        let [a, b] = first;
        assert_eq!(found, [a, b, made_up("c", "2")]);
    }

    #[test]
    fn the_newest_file_of_a_chat_counts() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, age: u64| {
            let path = folder.path().join(name);
            let file = File::create(&path).unwrap();
            let time = SystemTime::now() - std::time::Duration::from_secs(age);
            file.set_modified(time).unwrap();
            path
        };
        let (old, new) = (file("old", 60), file("new", 0));
        let gone = folder.path().join("gone");
        for [first, second] in [[&old, &new], [&new, &old], [&new, &gone], [&gone, &new]] {
            let chats = vec![
                made_up("a", first),
                made_up("b", &old),
                made_up("a", second),
            ];
            let wanted = [made_up("a", &new), made_up("b", &old)];
            assert_eq!(newest(chats), wanted, "{first:?} {second:?}");
        }
    }

    #[test]
    fn everything_is_found_in_the_same_order() {
        for count in [0, 1, 7, 8, 9, 1_000] {
            let places: Vec<u32> = (0..count).collect();
            let look = |place: &u32| (place % 3 > 0).then(|| place * 2);
            let expected: Vec<u32> = places.iter().filter_map(look).collect();
            assert_eq!(find(&places, look), expected, "{count}");
        }
    }

    #[test]
    fn addresses_become_folders() {
        assert_eq!(
            folder_of("file:///home/ana/B%C3%BCcher"),
            "/home/ana/Bücher"
        );
        assert_eq!(folder_of("file:///c%3A/Users/Ana%20M"), r"c:\Users\Ana M");
        assert_eq!(folder_of("file:///a%2"), "/a%2");
        assert_eq!(folder_of("file:///100%/%zz"), "/100%/%zz");
        assert_eq!(folder_of("/plain/path"), "/plain/path");
    }

    #[test]
    fn the_stamp_follows_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        assert_eq!(stamp(&path), None);
        fs::write(&path, "").unwrap();
        assert_eq!(stamp(&path), None);
        fs::write(&path, "one").unwrap();
        let first = stamp(&path).unwrap();
        assert_eq!(stamp(&path).unwrap(), first);
        fs::write(&path, "one more").unwrap();
        assert_ne!(stamp(&path).unwrap(), first);
        assert_eq!(stamp(folder.path()), None);
    }

    #[test]
    fn odd_ids_are_not_accepted() {
        for good in [
            "a",
            "20260501_101500_ab12",
            "agent:main/telegram",
            "محادثة 1",
        ] {
            assert!(is_session(good), "{good}");
        }
        for bad in ["", " ", "a\nb", "\0", &"x".repeat(201)] {
            assert!(!is_session(bad), "{bad}");
        }
    }
}
