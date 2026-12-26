//! The history of the brain folder as a normal Git repository.
//!
//! A person can open it with any Git program, without Mytopus. It is written here without a Git
//! library, because a row of snapshots needs only a small part of Git's format.
//!
//! Every change becomes a new pack, the file in which Git keeps many objects, and then the
//! branch `main` moves on to the new commit. Each file gets its final name only when it is
//! complete and on the disk, and the branch moves last. So a crash leaves the old state or the
//! new one. What it leaves half done is finished or removed by the next call.
//!
//! The files are only readable by the person: by their permissions on Mac and Linux, and on
//! Windows by the permissions that new files get from the folder they are in.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use sha1::{Digest, Sha1};
use thiserror::Error;

use crate::guard::clean;
use crate::names::{PathProblem, check_rel_path};

const BRANCH: &str = "refs/heads/main";
const PACKS: &str = "objects/pack";
/// Unfinished files. What is in here at the start of a call is left over from a crash.
const TEMP: &str = "tmp";
const FOLDERS: [&str; 5] = [PACKS, "objects/info", "refs/heads", "refs/tags", TEMP];
const LOCK: &str = "mytopus.lock";
/// The newest states, to see whether anything changed since then. There are two, because the
/// branch still points to the older one if a crash comes at the wrong moment.
const LAST: &str = "mytopus-last";
/// What [`History::rewrite`] still has to do: the new state or [`NOTHING`], and the packs that
/// stay
const REWRITE: &str = "mytopus-rewrite";
const NOTHING: &str = "nothing";

const HEAD: &str = "ref: refs/heads/main\n";
/// Without the list of former commits, which would keep erased ones alive
const CONFIG: &str =
    "[core]\n\trepositoryformatversion = 0\n\tbare = true\n\tlogAllRefUpdates = false\n";

const EMAIL: &str = "mytopus@localhost";
const MAX_NAME_BYTES: usize = 200;
const MAX_MESSAGE_BYTES: usize = 10_000;
/// Git has only 34 bits for the time in one of its files. They end in the year 2514.
const MAX_TIME: i64 = (1 << 34) - 1;

/// Smaller packs are always joined with the next change, bigger ones only now and then.
const SMALL_PACK_BYTES: u64 = if cfg!(test) { 3_000 } else { 1 << 20 };
/// Bigger packs are never touched again.
const BIG_PACK_BYTES: u64 = 1 << 26;
/// After this size a new pack is started, because the index of a pack has 31 bits for a place.
const MAX_PACK_BYTES: u64 = 1 << 30;

/// Why the history could not be written. The texts are for the person.
#[derive(Debug, Error)]
pub enum HistoryError {
    #[error("the history can't keep the file {0:?}: {1}")]
    Name(String, PathProblem),
    #[error("{0:?} is a file and a folder at the same time")]
    Clash(String),
    #[error("the folder for the history already has other files in it")]
    OtherUse,
    #[error("another program changed the history at the same moment")]
    Changed,
    #[error("the old history can't be erased yet, maybe because another program has it open: {0}")]
    InUse(io::Error),
    #[error("the history could not be saved: {0}")]
    Io(#[from] io::Error),
}

/// All files at one moment, for [`History::rewrite`]
#[derive(Clone, Default)]
pub struct Snapshot {
    /// Paths with forward slashes, and the contents
    pub files: BTreeMap<String, Vec<u8>>,
    pub author: String,
    pub message: String,
    /// In seconds
    pub unix_time: i64,
}

/// The history in one folder. Several threads and processes can use the same folder, they wait
/// for each other.
#[derive(Debug)]
pub struct History {
    dir: PathBuf,
}

impl History {
    /// Open the history in this folder, or start an empty one there.
    pub fn open(dir: &Path) -> Result<Self, HistoryError> {
        let is_empty = match fs::read_dir(dir) {
            Ok(mut entries) => entries.next().is_none(),
            Err(error) if error.kind() == ErrorKind::NotFound => true,
            Err(error) => return Err(error.into()),
        };
        // The second part is true for a copy that a Git program has made.
        let is_history =
            dir.join(LOCK).exists() || dir.join("HEAD").exists() && dir.join("objects").is_dir();
        if !is_empty && !is_history {
            return Err(HistoryError::OtherUse);
        }
        let history = Self {
            dir: dir.to_owned(),
        };
        let _lock = history.lock()?;
        match history.repair() {
            // That is no reason to stop the whole program. Later calls try it again.
            Ok(()) | Err(HistoryError::InUse(_)) => Ok(history),
            Err(error) => Err(error),
        }
    }

    /// Store all files as one commit and return its id, or `None` if nothing changed.
    ///
    /// Files that are not in `files` count as deleted. The time is in seconds.
    pub fn record(
        &self,
        files: &BTreeMap<String, Vec<u8>>,
        author: &str,
        message: &str,
        unix_time: i64,
    ) -> Result<Option<String>, HistoryError> {
        let _lock = self.lock()?;
        self.repair()?;
        let parent = self.tip()?;
        let mut last = self.last()?;
        last.retain(|state| Some(state.commit) == parent);
        let mut writer = Writer::new(self, self.known_objects()?);
        let (tree, _) = writer.add_files(files, &Stored::default())?;
        let is_same = match parent {
            None => files.is_empty(),
            Some(_) => last.iter().any(|state| state.tree == tree),
        };
        if is_same {
            return Ok(None);
        }
        let commit = commit(&tree, parent.as_ref(), author, message, unix_time);
        let commit = writer.add(Kind::Commit, &commit)?;
        let joined = writer.join(self.small_packs()?)?;
        writer.finish()?;
        last.insert(0, State { commit, tree });
        self.write(LAST, &last.iter().map(State::to_line).collect::<String>())?;
        self.move_branch(parent, commit)?;
        // The change is safe now. If another program has one of these packs open, that does no
        // harm, and the next change deletes them.
        let _ = self.remove_packs(&joined);
        Ok(Some(hex(&commit)))
    }

    /// Replace the whole history by these snapshots, the oldest first, and delete the old one.
    /// This is for a person who wants to erase something for good. Snapshots in which nothing
    /// changed are left out.
    ///
    /// If it returns an error or the program stops in the middle, the old contents can still be
    /// on the disk, and it has to be called again. Copies that somebody made of the folder are
    /// not touched, and nobody can promise that a disk really overwrites what it deletes.
    pub fn rewrite(
        &self,
        snapshots: impl IntoIterator<Item = Snapshot>,
    ) -> Result<(), HistoryError> {
        let _lock = self.lock()?;
        match self.repair() {
            // What an earlier call could not delete is deleted together with the rest.
            Ok(()) | Err(HistoryError::InUse(_)) => {}
            Err(error) => return Err(error),
        }
        // Nothing of the old history counts as known, so the new packs have all that is needed.
        let mut writer = Writer::new(self, HashSet::new());
        let mut before = Stored::default();
        let mut last: Option<State> = None;
        for snapshot in snapshots {
            let (tree, ids) = writer.add_files(&snapshot.files, &before)?;
            let is_same = match &last {
                None => snapshot.files.is_empty(),
                Some(last) => last.tree == tree,
            };
            if !is_same {
                let commit = commit(
                    &tree,
                    last.as_ref().map(|last| &last.commit),
                    &snapshot.author,
                    &snapshot.message,
                    snapshot.unix_time,
                );
                let commit = writer.add(Kind::Commit, &commit)?;
                last = Some(State { commit, tree });
            }
            before = Stored {
                files: snapshot.files,
                ids,
            };
        }
        let mut plan = last.map_or(format!("{NOTHING}\n"), |last| last.to_line());
        for pack in writer.finish()? {
            plan += &format!("{pack}\n");
        }
        self.write(REWRITE, &plan)?;
        self.finish_rewrite(&plan)
    }

    // -----------------------------------------------------------------------------------------
    // Crashes and other programs

    /// Keeps everybody else out until the returned file is closed. A crash closes it, too.
    fn lock(&self) -> Result<File, HistoryError> {
        make_folder(&self.dir)?;
        let mut options = private_file();
        let file = options
            .create(true)
            .truncate(false)
            .open(self.dir.join(LOCK))?;
        match file.lock() {
            // Some network drives can't do this.
            Err(error) if error.kind() != ErrorKind::Unsupported => Err(error.into()),
            _ => Ok(file),
        }
    }

    /// Create what is missing, and finish or remove what a crash has left.
    fn repair(&self) -> Result<(), HistoryError> {
        for folder in FOLDERS {
            make_folder(&self.dir.join(folder))?;
        }
        #[cfg(unix)]
        fs::set_permissions(
            &self.dir,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )?;
        sweep(&self.dir.join(TEMP), &[])?;
        if self.read("config")?.is_none() {
            self.write("config", CONFIG)?;
        }
        let head = self.read("HEAD")?.unwrap_or_default();
        if !head.starts_with("ref: ") && parse_id(head.trim_end()).is_none() {
            self.write("HEAD", HEAD)?;
        }
        let branch = self.read(BRANCH)?;
        if branch.is_some_and(|id| parse_id(id.trim_end()).is_none()) {
            // Without this, a damaged file would cut off the older history.
            let last = self.last()?;
            let id = last.first().map(|state| hex(&state.commit));
            self.write(BRANCH, &format!("{}\n", id.unwrap_or_default()))?;
        }
        match self.read(REWRITE)? {
            Some(plan) => self.finish_rewrite(&plan),
            None => Ok(()),
        }
    }

    /// Switch to the new history and delete everything else. Doing it twice does no harm.
    fn finish_rewrite(&self, plan: &str) -> Result<(), HistoryError> {
        let (state, packs) = plan.split_once('\n').unwrap_or_default();
        let last = State::from_line(state);
        let mut keep: Vec<PathBuf> = packs
            .lines()
            .flat_map(|pack| ["pack", "idx"].map(|ending| format!("{PACKS}/{pack}.{ending}")))
            .map(|name| self.dir.join(name))
            .collect();
        let is_damaged = last.is_none() && state != NOTHING;
        if is_damaged || !keep.iter().all(|file| file.exists()) {
            // Better keep the old history than lose both.
            return Ok(remove(&self.dir.join(REWRITE))?);
        }
        keep.extend(["HEAD", "config", LOCK, REWRITE].map(|name| self.dir.join(name)));
        keep.extend(FOLDERS.map(|name| self.dir.join(name)));
        self.write("config", CONFIG)?;
        self.write("HEAD", HEAD)?;
        if let Some(last) = last {
            keep.extend([LAST, BRANCH].map(|name| self.dir.join(name)));
            self.write(LAST, &last.to_line())?;
            self.move_branch(self.tip()?, last.commit)?;
        }
        sweep(&self.dir, &keep).map_err(HistoryError::InUse)?;
        sync_folder(&self.dir.join(PACKS));
        remove(&self.dir.join(REWRITE))?;
        sync_folder(&self.dir);
        Ok(())
    }

    /// The newest commit, from the file of the branch or from the list that `git gc` makes
    fn tip(&self) -> io::Result<Option<Id>> {
        if let Some(id) = self.read(BRANCH)? {
            return Ok(parse_id(id.trim_end()));
        }
        let packed = self.read("packed-refs")?.unwrap_or_default();
        Ok(packed
            .lines()
            .find_map(|line| parse_id(line.strip_suffix(BRANCH)?.trim_end())))
    }

    /// Let the branch point to another commit, in the way that all Git programs respect.
    fn move_branch(&self, from: Option<Id>, to: Id) -> Result<(), HistoryError> {
        let branch = self.dir.join(BRANCH);
        let lock = branch.with_extension("lock");
        let mut tries = 0;
        let mut file = loop {
            match create(&lock) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    tries += 1;
                    if tries > 20 {
                        // Git programs need it only for a moment. A crash has left this one.
                        remove(&lock)?;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                result => break result?,
            }
        };
        if self.tip()? != from {
            drop(file);
            remove(&lock)?;
            return Err(HistoryError::Changed);
        }
        write_data(&mut file, format!("{}\n", hex(&to)).as_bytes())?;
        file.sync_all()?;
        drop(file);
        rename(&lock, &branch)?;
        sync_folder(&self.dir.join("refs/heads"));
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Files

    fn read(&self, name: &str) -> io::Result<Option<String>> {
        match retry(|| fs::read(self.dir.join(name))) {
            Ok(data) => Ok(Some(String::from_utf8_lossy(&data).into_owned())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Replace a file. It has either the old content or all of the new one.
    fn write(&self, name: &str, text: &str) -> io::Result<()> {
        let path = self.dir.join(name);
        let temp = self.dir.join(TEMP).join("file");
        write_new(&temp, text.as_bytes())?;
        rename(&temp, &path)?;
        path.parent().map(sync_folder);
        Ok(())
    }

    fn last(&self) -> io::Result<Vec<State>> {
        let text = self.read(LAST)?.unwrap_or_default();
        Ok(text.lines().filter_map(State::from_line).collect())
    }

    /// The indexes of all complete packs
    fn indexes(&self) -> io::Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(self.dir.join(PACKS))? {
            let path = entry?.path();
            let is_index = path.extension().is_some_and(|ending| ending == "idx");
            if is_index && path.with_extension("pack").exists() {
                found.push(path);
            }
        }
        Ok(found)
    }

    /// Everything that is in the packs. A damaged index does not count, so its objects are
    /// written again when they are needed.
    fn known_objects(&self) -> io::Result<HashSet<Id>> {
        let mut known = HashSet::new();
        for index in self.indexes()? {
            let entries = read_index(&retry(|| fs::read(&index))?).unwrap_or_default();
            known.extend(entries.iter().map(|entry| entry.id));
        }
        Ok(known)
    }

    /// The packs that are joined with the next change, because Git gets slow with many packs.
    /// These are the small ones, and each one that is not bigger than all smaller ones together.
    /// So there are never many, and a big one is not written again with every change.
    fn small_packs(&self) -> io::Result<Vec<PathBuf>> {
        let mut packs = Vec::new();
        for index in self.indexes()? {
            // Other programs put more files next to their packs, and these belong together.
            let is_ours = ["rev", "bitmap", "keep", "mtimes", "promisor"]
                .iter()
                .all(|ending| !index.with_extension(ending).exists());
            if is_ours {
                let size = fs::metadata(index.with_extension("pack"))?.len();
                packs.push((size, index));
            }
        }
        packs.sort();
        let mut limit = SMALL_PACK_BYTES;
        packs.retain(|(size, _)| {
            let is_small = *size <= limit.min(BIG_PACK_BYTES);
            if is_small {
                limit += size;
            }
            is_small
        });
        Ok(packs.into_iter().map(|(_, index)| index).collect())
    }

    /// Delete packs of which all objects are in another pack, too.
    fn remove_packs(&self, indexes: &[PathBuf]) -> io::Result<()> {
        // Some Git programs make this list of all packs. It is only there to make them faster.
        remove(&self.dir.join(PACKS).join("multi-pack-index"))?;
        for index in indexes {
            // The index comes last, so that a pack in use is found again by the next call.
            remove(&index.with_extension("pack"))?;
            remove(index)?;
        }
        Ok(())
    }
}

/// A commit and its root folder
struct State {
    commit: Id,
    tree: Id,
}

impl State {
    fn to_line(&self) -> String {
        format!("{} {}\n", hex(&self.commit), hex(&self.tree))
    }

    fn from_line(line: &str) -> Option<Self> {
        let (commit, tree) = line.split_once(' ')?;
        Some(Self {
            commit: parse_id(commit)?,
            tree: parse_id(tree)?,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Objects

/// Git names every object by the SHA-1 of its content. This is only a name, nothing here is
/// protected by it.
type Id = [u8; 20];

#[derive(Clone, Copy)]
enum Kind {
    Commit = 1,
    Tree = 2,
    Blob = 3,
}

fn object_id(kind: Kind, data: &[u8]) -> Id {
    let name = match kind {
        Kind::Commit => "commit",
        Kind::Tree => "tree",
        Kind::Blob => "blob",
    };
    let mut hash = Sha1::new();
    hash.update(format!("{name} {}\0", data.len()));
    hash.update(data);
    hash.finalize().into()
}

fn hex(id: &Id) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_id(text: &str) -> Option<Id> {
    let digits: &[u8; 40] = text.as_bytes().try_into().ok()?;
    let mut id = Id::default();
    for (byte, digits) in id.iter_mut().zip(digits.as_chunks().0) {
        let [high, low] = digits.map(|digit| char::from(digit).to_digit(16));
        *byte = (high? << 4 | low?) as u8;
    }
    Some(id)
}

fn commit(tree: &Id, parent: Option<&Id>, author: &str, message: &str, unix_time: i64) -> Vec<u8> {
    let parent = parent.map_or(String::new(), |id| format!("parent {}\n", hex(id)));
    let author = one_line(author);
    let time = unix_time.clamp(0, MAX_TIME);
    let message = clean(message);
    let message = message.trim();
    let message = message[..message.floor_char_boundary(MAX_MESSAGE_BYTES)].trim_end();
    let message = if message.is_empty() {
        "Change"
    } else {
        message
    };
    format!(
        "tree {}\n{parent}author {author} <{EMAIL}> {time} +0000\ncommitter Mytopus <{EMAIL}> {time} +0000\n\n{message}\n",
        hex(tree),
    )
    .into_bytes()
}

/// The name as a part of the line in which Git keeps it, followed by the address in `<...>`
fn one_line(name: &str) -> String {
    let name = clean(name).replace(['<', '>'], " ");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name[..name.floor_char_boundary(MAX_NAME_BYTES)].trim_end();
    // Some Git programs drop these signs at both ends and then refuse an empty name.
    if name
        .trim_matches(['.', ',', ':', ';', '"', '\'', '\\', ' '])
        .is_empty()
    {
        "Mytopus".to_owned()
    } else {
        name.to_owned()
    }
}

/// Git gives a meaning to some files, in every folder, and `git fsck` checks their content. A
/// skill from the internet can have them, too. In the history they get one more `_`, so that
/// nothing in them can disturb a Git program.
fn stored_name(name: &str) -> String {
    let start = name.trim_end_matches('_').to_ascii_lowercase();
    let is_special = match start.split_once('~') {
        // The short names that Windows gives to files, such as `GITMOD~1`
        Some((_, number)) => start.len() == 8 && number.bytes().all(|c| c.is_ascii_digit()),
        None => [".gitmodules", ".gitattributes"].contains(&start.as_str()),
    };
    if is_special {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

/// Files with their contents and ids
#[derive(Default)]
struct Stored {
    files: BTreeMap<String, Vec<u8>>,
    ids: BTreeMap<String, Id>,
}

#[derive(Default)]
struct Folder {
    files: BTreeMap<String, Id>,
    folders: BTreeMap<String, Folder>,
}

impl Folder {
    fn from_paths(ids: &BTreeMap<String, Id>) -> Self {
        let mut root = Self::default();
        for (path, id) in ids {
            let (parents, name) = path.rsplit_once('/').unwrap_or(("", path));
            let mut folder = &mut root;
            for parent in parents.split_terminator('/') {
                folder = folder.folders.entry(stored_name(parent)).or_default();
            }
            folder.files.insert(stored_name(name), *id);
        }
        root
    }
}

/// Puts new objects into packs
struct Writer<'a> {
    history: &'a History,
    /// These objects are already there.
    known: HashSet<Id>,
    open: Option<Pack>,
    finished: Vec<String>,
}

impl<'a> Writer<'a> {
    fn new(history: &'a History, known: HashSet<Id>) -> Self {
        Self {
            history,
            known,
            open: None,
            finished: Vec::new(),
        }
    }

    /// Store all files and folders. Returns the ids of the root folder and of the files.
    /// Contents that are still the same as `before` are not even looked at.
    fn add_files(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        before: &Stored,
    ) -> Result<(Id, BTreeMap<String, Id>), HistoryError> {
        let mut ids = BTreeMap::new();
        for (path, content) in files {
            let known = before.ids.get(path);
            if known.is_none() {
                check_rel_path(path)
                    .map_err(|problem| HistoryError::Name(path.clone(), problem))?;
            }
            let id = match known {
                Some(id) if before.files.get(path) == Some(content) => *id,
                _ => self.add(Kind::Blob, content)?,
            };
            ids.insert(path.clone(), id);
        }
        let root = self.add_folder(&Folder::from_paths(&ids))?;
        Ok((root, ids))
    }

    fn add_folder(&mut self, folder: &Folder) -> Result<Id, HistoryError> {
        // Git sorts a folder as if its name ended with a slash.
        let mut entries: Vec<(String, &str, Id)> = Vec::new();
        for (name, inner) in &folder.folders {
            if folder.files.contains_key(name) {
                return Err(HistoryError::Clash(name.clone()));
            }
            entries.push((format!("{name}/"), "40000", self.add_folder(inner)?));
        }
        for (name, id) in &folder.files {
            entries.push((name.clone(), "100644", *id));
        }
        entries.sort();
        let mut data = Vec::new();
        for (name, mode, id) in entries {
            data.extend(format!("{mode} {}\0", name.trim_end_matches('/')).bytes());
            data.extend(id);
        }
        self.add(Kind::Tree, &data)
    }

    fn add(&mut self, kind: Kind, data: &[u8]) -> Result<Id, HistoryError> {
        let id = object_id(kind, data);
        if self.known.insert(id) {
            let mut zip = ZlibEncoder::new(object_start(kind, data.len()), Compression::default());
            zip.write_all(data)?;
            self.pack()?.add(id, &zip.finish()?)?;
        }
        Ok(id)
    }

    /// Put everything from older packs into the new one, too. Returns the packs that are not
    /// needed any more.
    fn join(&mut self, indexes: Vec<PathBuf>) -> Result<Vec<PathBuf>, HistoryError> {
        let pack = self.pack()?;
        let mut seen = HashSet::new();
        let mut joined = Vec::new();
        for index in indexes {
            let data = fs::read(index.with_extension("pack"))?;
            let entries = read_index(&fs::read(&index)?);
            // Damaged packs stay as they are, and some of other programs, too.
            if let Some(objects) = entries.and_then(|entries| split_pack(&data, entries)) {
                for (id, object) in objects {
                    if seen.insert(id) {
                        pack.add(id, object)?;
                    }
                }
                joined.push(index);
            }
        }
        Ok(joined)
    }

    /// The pack for the next object
    fn pack(&mut self) -> io::Result<&mut Pack> {
        if let Some(full) = self.open.take_if(|pack| pack.size > MAX_PACK_BYTES) {
            self.finished.push(full.finish(self.history)?);
        }
        match &mut self.open {
            Some(pack) => Ok(pack),
            none => Ok(none.insert(Pack::create(self.history)?)),
        }
    }

    /// Complete the last pack. Returns the names of all new ones.
    fn finish(mut self) -> Result<Vec<String>, HistoryError> {
        if let Some(pack) = self.open {
            self.finished.push(pack.finish(self.history)?);
        }
        Ok(self.finished)
    }
}

// ---------------------------------------------------------------------------------------------
// Packs

/// A pack that is being written
struct Pack {
    file: BufWriter<File>,
    size: u64,
    entries: Vec<Entry>,
}

/// Where an object is in a pack
struct Entry {
    id: Id,
    crc: u32,
    place: u32,
}

impl Pack {
    fn create(history: &History) -> io::Result<Self> {
        let mut file = BufWriter::new(create(&history.dir.join(TEMP).join("pack"))?);
        // The number of objects is not known yet, so it is written at the end.
        let start = b"PACK\0\0\0\x02\0\0\0\0";
        file.write_all(start)?;
        Ok(Self {
            file,
            size: start.len() as u64,
            entries: Vec::new(),
        })
    }

    /// Add an object in the form that it has inside a pack.
    fn add(&mut self, id: Id, object: &[u8]) -> io::Result<()> {
        self.entries.push(Entry {
            id,
            crc: crc(object),
            place: u32::try_from(self.size).map_err(io::Error::other)?,
        });
        self.size += object.len() as u64;
        self.file.write_all(object)
    }

    /// Complete the pack with its index and move both to the other packs. Returns the name.
    fn finish(mut self, history: &History) -> io::Result<String> {
        let mut file = self.file.into_inner()?;
        file.seek(SeekFrom::Start(8))?;
        write_data(&mut file, &(self.entries.len() as u32).to_be_bytes())?;
        file.rewind()?;
        let mut hash = Sha1::new();
        let mut part = vec![0; 1 << 16];
        loop {
            let length = file.read(&mut part)?;
            if length == 0 {
                break;
            }
            hash.update(&part[..length]);
        }
        let checksum: Id = hash.finalize().into();
        write_data(&mut file, &checksum)?;
        file.sync_all()?;
        drop(file);
        let temp = history.dir.join(TEMP);
        let index = write_index(&mut self.entries, &checksum);
        write_new(&temp.join("index"), &index)?;
        let name = format!("pack-{}", hex(&checksum));
        let packs = history.dir.join(PACKS);
        // In this order, a crash can only leave an index without a pack. Git ignores that.
        rename(&temp.join("index"), &packs.join(format!("{name}.idx")))?;
        rename(&temp.join("pack"), &packs.join(format!("{name}.pack")))?;
        sync_folder(&packs);
        Ok(name)
    }
}

/// An object in a pack starts with its kind and its length, with seven bits of it in each byte.
fn object_start(kind: Kind, length: usize) -> Vec<u8> {
    let mut start = Vec::new();
    let mut byte = (kind as u8) << 4 | (length & 15) as u8;
    let mut rest = length >> 4;
    while rest > 0 {
        // The highest bit says that one more byte follows.
        start.push(byte | 0x80);
        byte = (rest & 0x7f) as u8;
        rest >>= 7;
    }
    start.push(byte);
    start
}

fn crc(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(data);
    crc.sum()
}

const INDEX_START: &[u8] = b"\xfftOc\0\0\0\x02";

/// The index of a pack: how many ids start with each byte or a lower one, then the ids, the
/// checksums and the places, all in the order of the ids
fn write_index(entries: &mut [Entry], pack_checksum: &Id) -> Vec<u8> {
    entries.sort_unstable_by_key(|entry| entry.id);
    let mut index = INDEX_START.to_vec();
    for first in 0..=u8::MAX {
        let count = entries.partition_point(|entry| entry.id[0] <= first);
        index.extend((count as u32).to_be_bytes());
    }
    index.extend(entries.iter().flat_map(|entry| entry.id));
    index.extend(entries.iter().flat_map(|entry| entry.crc.to_be_bytes()));
    index.extend(entries.iter().flat_map(|entry| entry.place.to_be_bytes()));
    index.extend(pack_checksum);
    let checksum: Id = Sha1::digest(&index).into();
    index.extend(checksum);
    index
}

/// Read an index. `None` if it is damaged or has another format.
fn read_index(index: &[u8]) -> Option<Vec<Entry>> {
    let (counts, rest) = index
        .strip_prefix(INDEX_START)?
        .split_first_chunk::<1024>()?;
    let count = u32::from_be_bytes(*counts.last_chunk()?) as usize;
    let (ids, rest) = rest.split_at_checked(count.checked_mul(20)?)?;
    let (crcs, rest) = rest.split_at_checked(count.checked_mul(4)?)?;
    let (places, _) = rest.split_at_checked(count.checked_mul(4)?)?;
    let ids = ids.as_chunks::<20>().0.iter();
    let numbers = crcs
        .as_chunks::<4>()
        .0
        .iter()
        .zip(places.as_chunks::<4>().0);
    let entries = ids.zip(numbers).map(|(id, (crc, place))| Entry {
        id: *id,
        crc: u32::from_be_bytes(*crc),
        place: u32::from_be_bytes(*place),
    });
    Some(entries.collect())
}

/// The objects as they are in a pack. `None` if it is damaged, or if an object is only written
/// as a difference to another one, which other programs do.
fn split_pack(pack: &[u8], mut entries: Vec<Entry>) -> Option<Vec<(Id, &[u8])>> {
    entries.sort_unstable_by_key(|entry| entry.place);
    // There is a checksum at the end.
    let end = pack.len().checked_sub(size_of::<Id>())?;
    let ends = entries.iter().skip(1).map(|entry| entry.place as usize);
    entries
        .iter()
        .zip(ends.chain([end]))
        .map(|(entry, end)| {
            let object = pack.get(entry.place as usize..end)?;
            let is_whole = matches!(object.first()? >> 4 & 7, 1..=4);
            (is_whole && crc(object) == entry.crc).then_some((entry.id, object))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Files

fn private_file() -> fs::OpenOptions {
    let mut options = File::options();
    options.read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn create(path: &Path) -> io::Result<File> {
    #[cfg(test)]
    tests::step()?;
    private_file().create_new(true).open(path)
}

fn write_data(file: &mut File, data: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    if let Err(crash) = tests::step() {
        file.write_all(&data[..data.len() / 2])?;
        return Err(crash);
    }
    file.write_all(data)
}

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut file = create(path)?;
    write_data(&mut file, data)?;
    file.sync_all()
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    tests::step()?;
    retry(|| fs::rename(from, to))
}

/// Delete a file, if it is there.
fn remove(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    tests::step()?;
    match retry(|| fs::remove_file(path)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn remove_folder(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    tests::step()?;
    retry(|| fs::remove_dir_all(path))
}

fn make_folder(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    #[cfg(test)]
    tests::step()?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(path)
}

/// Delete everything in a folder but the files and the folders in `keep`. Other files in these
/// folders are deleted, too. One problem does not stop the rest.
fn sweep(folder: &Path, keep: &[PathBuf]) -> io::Result<()> {
    let mut result = Ok(());
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    // The objects come last, after all that points to them, so that Git never misses one.
    entries.sort_by_key(|entry| entry.file_name() == "objects");
    for entry in entries {
        let path = entry.path();
        // For a link this is not true, so nothing outside of the folder is touched.
        let is_folder = entry.file_type()?.is_dir();
        let is_kept = keep.iter().any(|kept| kept.starts_with(&path));
        let done = match (is_folder, is_kept) {
            (true, true) => sweep(&path, keep),
            (false, true) => Ok(()),
            (true, false) => remove_folder(&path),
            // On Windows, a link to a folder is deleted like a folder.
            (false, false) => {
                remove(&path).or_else(|error| fs::remove_dir(&path).map_err(|_| error))
            }
        };
        result = result.and(done);
    }
    result
}

/// After a power cut, a new name is only there if its folder was saved, too. Windows does that
/// by itself, and some network drives can't do it.
fn sync_folder(folder: &Path) {
    if cfg!(unix) {
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
    }
}

/// Virus scanners and search programs on Windows open a new file for a moment. Nobody can rename
/// or delete it then, but a little later it works.
fn retry<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..20 {
        match action() {
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
    action()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use proptest::prelude::*;
    use tempfile::TempDir;

    use super::*;

    type Files = BTreeMap<String, Vec<u8>>;

    const NOW: i64 = 1_766_620_800;

    thread_local! {
        static STEPS_LEFT: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// Fails from a chosen moment on, as if the computer was switched off.
    pub(super) fn step() -> io::Result<()> {
        match STEPS_LEFT.get() {
            Some(0) => Err(io::Error::other("crash")),
            Some(left) => {
                STEPS_LEFT.set(Some(left - 1));
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn files(list: &[(&str, &str)]) -> Files {
        list.iter()
            .map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec()))
            .collect()
    }

    fn snapshot(files: &Files, message: &str) -> Snapshot {
        Snapshot {
            files: files.clone(),
            author: "Anna".into(),
            message: message.into(),
            unix_time: NOW,
        }
    }

    fn record(dir: &Path, files: &Files) -> Option<String> {
        let history = History::open(dir).unwrap();
        history.record(files, "Anna", "Test", NOW).unwrap()
    }

    fn has_git() -> bool {
        let found = Command::new("git").arg("--version").output().is_ok();
        if !found {
            // The test program hides what is printed with `println!`.
            let note = "Git is not installed, so a test with the real Git program was skipped.";
            let _ = writeln!(io::stderr(), "{note}");
        }
        found
    }

    /// The real Git program. It must not see the settings of the person who runs the tests.
    fn git_program(home: &Path) -> Command {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join("no-settings"))
            .env("HOME", home.join("no-home"))
            .env("XDG_CONFIG_HOME", home.join("no-home"))
            .env("LC_ALL", "C");
        for role in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{role}_NAME"), "Somebody")
                .env(format!("GIT_{role}_EMAIL"), "somebody@example.org");
        }
        command
    }

    fn output(command: &mut Command) -> String {
        let output = command.output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{command:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        output(git_program(dir).arg("--git-dir").arg(dir).args(args))
    }

    /// Let the real Git check everything. It must not even have a warning.
    fn assert_healthy(dir: &Path) {
        let mut command = git_program(dir);
        command.arg("--git-dir").arg(dir);
        command.args(["fsck", "--strict", "--no-dangling", "--no-progress"]);
        let output = command.output().unwrap();
        let text = [output.stdout, output.stderr].concat();
        let text = String::from_utf8_lossy(&text);
        // These lines only say that there is no commit yet.
        let mut problems = text.lines().filter(|line| !line.starts_with("notice: "));
        assert!(
            output.status.success() && problems.next().is_none(),
            "{text}"
        );
    }

    fn read_folder(folder: &Path) -> Files {
        let mut files = Files::new();
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if !path.is_dir() {
                files.insert(name, fs::read(path).unwrap());
            } else if name != ".git" {
                for (inner, content) in read_folder(&path) {
                    files.insert(format!("{name}/{inner}"), content);
                }
            }
        }
        files
    }

    fn copy_folder(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let path = entry.unwrap().path();
            let copy = to.join(path.file_name().unwrap());
            if path.is_dir() {
                copy_folder(&path, &copy);
            } else {
                fs::copy(path, copy).unwrap();
            }
        }
    }

    /// The root folders of all commits, the newest first
    fn trees(dir: &Path) -> Vec<String> {
        let trees = git(dir, &["log", "--all", "--format=%T"]);
        trees.lines().map(str::to_owned).collect()
    }

    /// Everything that is in the repository, even if no commit uses it
    fn objects(dir: &Path) -> String {
        let format = "--batch-check=%(objectname)";
        git(dir, &["cat-file", "--batch-all-objects", format])
    }

    /// All files of the newest commit, as they are in a copy made by the real Git
    fn clone(dir: &Path) -> Files {
        let copy = TempDir::new().unwrap();
        let mut command = git_program(copy.path());
        command.args(["-c", "core.longpaths=true", "clone", "--quiet"]);
        output(command.arg(dir).arg(copy.path().join("copy")));
        read_folder(&copy.path().join("copy"))
    }

    #[test]
    fn real_git_reads_the_history() {
        if !has_git() {
            return;
        }
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("My files – ملفاتي").join("history.git");
        let history = History::open(&dir).unwrap();
        assert_healthy(&dir);

        // Git sorts `a` like `a/`, so between `a.md` and `a0.md`.
        let mut state = files(&[
            ("a/one.md", "1"),
            ("a-b/two.md", "2"),
            ("a.md", "3"),
            ("a0.md", "4"),
            ("empty.md", ""),
            ("personal/facts/日本語 メモ.md", "メモ\r\n\r\n"),
            ("projects/Büro/facts/قهوة.md", "\u{feff}قهوة"),
            ("deep/1/2/3/4/5/6/🐙 file.md", "deep"),
            (".gitignore", "*"),
            (".gitmodules", "[submodule \"../../x\"]\n\turl = -u./x\n["),
            ("skills/x/.GitAttributes", "* filter=x\n[attr]a=b=c\n"),
            ("skills/x/GITMOD~1", "[submodule"),
        ]);
        let long = format!("{}/{}.md", "x".repeat(100), "ö".repeat(48));
        state.insert(long, (0..=255).cycle().take(300_000).collect());
        let odd = [
            ("Anna Muster", "First change", NOW),
            ("", "", -5),
            (" .,; ", " \n\t\n", i64::MAX),
            (
                "A <b@example.org> 1 +0000\nparent x",
                "a\0b\n\ntree x\r\nc",
                0,
            ),
            ("محمد 山田 🐙", "Über \u{202e}alles\n\n# 1", NOW + 9),
            ("\u{0}\u{7f}<>", &"long ".repeat(9_000), NOW),
        ];
        let mut ids = Vec::new();
        for (author, message, time) in odd {
            state.insert("a/one.md".into(), message.into());
            let id = history.record(&state, author, message, time).unwrap();
            ids.push(id.unwrap());
            assert_healthy(&dir);
        }
        ids.reverse();
        let log = git(&dir, &["log", "--format=%H"]);
        assert_eq!(log.lines().collect::<Vec<_>>(), ids);

        let log = git(&dir, &["log", "--reverse", "-z", "--format=%an|%ae|%at|%B"]);
        let log: Vec<&str> = log.split('\0').collect();
        let last = MAX_TIME;
        assert_eq!(
            log[..5],
            [
                format!("Anna Muster|{EMAIL}|{NOW}|First change\n"),
                format!("Mytopus|{EMAIL}|0|Change\n"),
                format!("Mytopus|{EMAIL}|{last}|Change\n"),
                format!("A b@example.org 1 +0000 parent x|{EMAIL}|0|ab\n\ntree x\nc\n"),
                format!("محمد 山田 🐙|{EMAIL}|{}|Über alles\n\n# 1\n", NOW + 9),
            ]
        );
        assert!(log[5].len() < MAX_MESSAGE_BYTES + 100);
        let shown = git(&dir, &["show", "--format=%cn|%ce", "--stat", "main~4"]);
        assert!(shown.starts_with("Mytopus|mytopus@localhost\n"), "{shown}");
        assert!(shown.contains("a/one.md"), "{shown}");

        for name in [
            ".gitmodules",
            "skills/x/.GitAttributes",
            "skills/x/GITMOD~1",
        ] {
            let content = state.remove(name).unwrap();
            state.insert(format!("{name}_"), content);
        }
        assert_eq!(clone(&dir), state);
    }

    #[test]
    fn only_changes_make_commits() {
        let temp = TempDir::new().unwrap();
        let none = Files::new();
        let one = files(&[("a.md", "1")]);
        let two = files(&[("a.md", "1"), ("b/c.md", "2")]);
        assert_eq!(record(temp.path(), &none), None);
        for state in [&one, &two, &one, &none, &two] {
            assert!(record(temp.path(), state).is_some());
            assert_eq!(record(temp.path(), state), None);
        }
        let history = History::open(temp.path()).unwrap();
        history.rewrite([snapshot(&one, "1")]).unwrap();
        assert_eq!(record(temp.path(), &one), None);
        history.rewrite([]).unwrap();
        assert_eq!(record(temp.path(), &none), None);
        assert!(record(temp.path(), &one).is_some());
    }

    #[test]
    fn refuses_what_can_not_be_stored() {
        let temp = TempDir::new().unwrap();
        let history = History::open(temp.path()).unwrap();
        let good = files(&[("a.md", "1")]);
        assert!(record(temp.path(), &good).is_some());
        for name in [
            "",
            "../a.md",
            "/a.md",
            "x\\y",
            ".git/config",
            "a/.GIT/b",
            "con",
            "a//b",
        ] {
            let bad = files(&[("0.md", "new"), (name, "x")]);
            let error = history.record(&bad, "Anna", "x", NOW).unwrap_err();
            assert!(matches!(error, HistoryError::Name(..)), "{name}");
            let error = history.rewrite([snapshot(&bad, "x")]).unwrap_err();
            assert!(matches!(error, HistoryError::Name(..)), "{name}");
        }
        let clash = files(&[("x/a", "1"), ("x/a/b", "2")]);
        let error = history.record(&clash, "Anna", "x", NOW).unwrap_err();
        assert!(matches!(error, HistoryError::Clash(name) if name == "a"));
        assert_eq!(record(temp.path(), &good), None);

        let other = TempDir::new().unwrap();
        fs::write(other.path().join("photo.jpg"), "x").unwrap();
        let error = History::open(other.path()).unwrap_err();
        assert!(matches!(error, HistoryError::OtherUse));
        assert_eq!(read_folder(other.path()).len(), 1);
    }

    /// Let an action crash at each moment at which it changes a file, every time with a new copy
    /// of the same history. Returns the number of crashes.
    fn crash_everywhere(
        start: &Path,
        action: impl Fn(&Path) -> Result<(), HistoryError> + Sync,
        check: impl Fn(&Path) + Sync,
    ) -> usize {
        let crashes = AtomicUsize::new(0);
        let crash_from = |first: usize| {
            for steps in (first..).step_by(8) {
                let temp = TempDir::new().unwrap();
                copy_folder(start, temp.path());
                STEPS_LEFT.set(Some(steps));
                let result = action(temp.path());
                STEPS_LEFT.set(None);
                check(temp.path());
                if result.is_ok() {
                    break;
                }
                crashes.fetch_add(1, Ordering::Relaxed);
            }
        };
        thread::scope(|scope| {
            for first in 0..8 {
                let crash_from = &crash_from;
                scope.spawn(move || crash_from(first));
            }
        });
        crashes.into_inner()
    }

    #[test]
    fn survives_a_crash_when_it_is_created() {
        let empty = TempDir::new().unwrap();
        let open = |dir: &Path| History::open(dir).map(drop);
        let crashes = crash_everywhere(empty.path(), open, |dir| {
            let one = files(&[("a.md", "1")]);
            assert!(record(dir, &one).is_some());
            assert_eq!(record(dir, &one), None);
            if has_git() {
                assert_healthy(dir);
            }
        });
        assert!(crashes > 8, "{crashes}");
    }

    #[test]
    fn survives_a_crash_when_a_change_is_saved() {
        if !has_git() {
            return;
        }
        let temp = TempDir::new().unwrap();
        let mut state = files(&[("a.md", "1"), ("b/c.md", "2")]);
        for count in 0..3 {
            state.insert(format!("b/{count}.md"), vec![b'x'; count]);
            record(temp.path(), &state).unwrap();
        }
        let old = trees(temp.path());
        state.insert("new.md".into(), b"new".to_vec());
        let save = |dir: &Path| {
            let history = History::open(dir)?;
            history.record(&state, "Anna", "New", NOW).map(drop)
        };
        let crashes = crash_everywhere(temp.path(), save, |dir| {
            assert_healthy(dir);
            let now = trees(dir);
            assert!(now.ends_with(&old) && now.len() <= old.len() + 1);
            save(dir).unwrap();
            assert_healthy(dir);
            assert_eq!(trees(dir).len(), old.len() + 1);
            assert_eq!(record(dir, &state), None);
        });
        assert!(crashes > 12, "{crashes}");
    }

    #[test]
    fn survives_a_crash_when_the_past_is_erased() {
        if !has_git() {
            return;
        }
        let temp = TempDir::new().unwrap();
        let mut states = Vec::new();
        for count in 0..4 {
            let mut state = files(&[("a.md", "1"), ("b/secret.md", "erase me")]);
            state.insert(format!("b/{count}.md"), vec![b'x'; count]);
            record(temp.path(), &state).unwrap();
            states.push(state);
        }
        git(temp.path(), &["branch", "other", "main~1"]);
        let old = trees(temp.path());
        for state in &mut states {
            state.remove("b/secret.md");
        }
        for length in [0, 4] {
            let erase = |dir: &Path| {
                let snapshots = states[..length].iter().map(|state| snapshot(state, "New"));
                History::open(dir)?.rewrite(snapshots)
            };
            let clean = TempDir::new().unwrap();
            erase(clean.path()).unwrap();
            let (new, new_objects) = (trees(clean.path()), objects(clean.path()));
            let crashes = crash_everywhere(temp.path(), erase, |dir| {
                assert_healthy(dir);
                History::open(dir).unwrap();
                assert_healthy(dir);
                let now = trees(dir);
                assert!(now == old || now == new);
                erase(dir).unwrap();
                assert_healthy(dir);
                assert_eq!(
                    (trees(dir), objects(dir)),
                    (new.clone(), new_objects.clone())
                );
            });
            assert!(crashes > 12, "{crashes}");
        }
    }

    #[test]
    fn works_together_with_other_programs() {
        if !has_git() {
            return;
        }
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("history.git");
        let mut state = Files::new();
        for count in 0..60 {
            state.insert(format!("facts/{count}.md"), vec![b'a'; count * 9]);
            record(&dir, &state).unwrap();
        }
        // This makes one big pack, in which most folders are differences to others.
        git(&dir, &["gc", "--quiet", "--prune=now"]);
        assert!(!dir.join(BRANCH).exists());
        assert_eq!(record(&dir, &state), None);
        state.insert("facts/0.md".into(), b"new".to_vec());
        record(&dir, &state).unwrap();
        assert_healthy(&dir);
        assert_eq!(trees(&dir).len(), 61);

        // Somebody changes the history itself.
        let copy = temp.path().join("copy");
        output(git_program(&copy).arg("clone").args([&dir, &copy]));
        fs::write(copy.join("other.md"), "other").unwrap();
        for args in [&["add", "."][..], &["commit", "-qm", "x"], &["push", "-q"]] {
            output(git_program(&copy).arg("-C").arg(&copy).args(args));
        }
        git(&dir, &["tag", "-a", "-m", "x", "v1"]);
        git(&dir, &["multi-pack-index", "write"]);
        record(&dir, &state).unwrap();
        assert_healthy(&dir);
        assert_eq!(trees(&dir).len(), 63);
        assert_eq!(clone(&dir), state);

        // Nothing of all that is left after this.
        git(&dir, &["config", "core.logAllRefUpdates", "always"]);
        git(&dir, &["update-ref", "refs/heads/old", "main~5"]);
        let history = History::open(&dir).unwrap();
        history.rewrite([snapshot(&state, "x")]).unwrap();
        assert_healthy(&dir);
        assert_eq!(trees(&dir).len(), 1);
        assert_eq!(clone(&dir), state);
        let mut names: Vec<String> = read_folder(&dir).into_keys().collect();
        names.retain(|name| !name.starts_with("objects/pack/pack-"));
        assert_eq!(names, ["HEAD", "config", LAST, LOCK, BRANCH],);
    }

    #[test]
    fn many_changes_make_few_packs() {
        let temp = TempDir::new().unwrap();
        let history = History::open(temp.path()).unwrap();
        let mut most = 0;
        for count in 0..80 {
            // Nothing in it repeats, so it stays long in the pack.
            let text: String = (0..count)
                .map(|n| hex(&object_id(Kind::Blob, &[count, n])))
                .collect();
            record(temp.path(), &files(&[("a.md", &text)])).unwrap();
            most = most.max(history.indexes().unwrap().len());
        }
        assert!((3..8).contains(&most), "{most}");
        if has_git() {
            assert_healthy(temp.path());
            assert_eq!(trees(temp.path()).len(), 80);
        }
    }

    #[test]
    fn many_programs_can_write_at_once() {
        let temp = TempDir::new().unwrap();
        thread::scope(|scope| {
            for writer in 0..4 {
                let dir = temp.path();
                scope.spawn(move || {
                    for count in 0..8 {
                        let state = files(&[("a.md", &format!("{writer} {count}"))]);
                        assert!(record(dir, &state).is_some());
                    }
                });
            }
        });
        if has_git() {
            assert_healthy(temp.path());
            assert_eq!(trees(temp.path()).len(), 32);
        }
    }

    #[test]
    fn survives_damaged_files() {
        let temp = TempDir::new().unwrap();
        let one = files(&[("a.md", "1"), ("b/c.md", "2")]);
        let two = files(&[("a.md", "1")]);
        let first = record(temp.path(), &one).unwrap();
        for name in read_folder(temp.path()).into_keys().chain([REWRITE.into()]) {
            for damage in [
                &b""[..],
                b"\n",
                b"nothing",
                b"\xff\0 x\ny",
                first.as_bytes(),
            ] {
                let copy = TempDir::new().unwrap();
                copy_folder(temp.path(), copy.path());
                let whole = fs::read(copy.path().join(&name)).unwrap_or_default();
                let half = &whole[..whole.len() / 2];
                fs::write(copy.path().join(&name), [half, damage].concat()).unwrap();
                assert!(record(copy.path(), &two).is_some(), "{name}");
                assert_eq!(record(copy.path(), &two), None, "{name}");
            }
        }
    }

    #[test]
    fn reads_only_whole_ids() {
        let id = "0123456789abcdefABCDEF0123456789abcdef01";
        assert_eq!(hex(&parse_id(id).unwrap()), id.to_lowercase());
        for bad in ["", "0", &id[1..], &format!("{id}0"), &id.replace('a', "g")] {
            assert_eq!(parse_id(bad), None);
        }
        assert_eq!(parse_id(&"ä".repeat(20)), None);
    }

    proptest! {
        #[test]
        fn damaged_packs_are_no_problem(
            contents in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..50), 1..9),
            place in any::<prop::sample::Index>(),
            byte in any::<u8>(),
            length in any::<prop::sample::Index>(),
        ) {
            let mut pack = b"PACK\0\0\0\x02\0\0\0\0".to_vec();
            let mut entries = Vec::new();
            for content in &contents {
                let place = pack.len() as u32;
                let object = [object_start(Kind::Blob, content.len()), content.clone()].concat();
                pack.extend(&object);
                entries.push(Entry { id: object_id(Kind::Blob, content), crc: crc(&object), place });
            }
            let index = write_index(&mut entries, &Id::default());
            pack.extend([0; 20]);
            let split = |index: &[u8], pack: &[u8]| {
                Some(split_pack(pack, read_index(index)?)?.len())
            };
            prop_assert_eq!(split(&index, &pack), Some(contents.len()));
            for (index, pack) in [(true, false), (false, true)].map(|(in_index, in_pack)| {
                let change = |data: &[u8], wanted: bool| {
                    let mut data = data.to_vec();
                    if wanted {
                        let place = place.index(data.len());
                        data[place] ^= byte;
                        data.truncate(length.index(data.len() * 2));
                    }
                    data
                };
                (change(&index, in_index), change(&pack, in_pack))
            }) {
                split(&index, &pack);
            }
        }
    }
}
