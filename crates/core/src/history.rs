//! The history of the brain folder as a normal Git repository.
//!
//! A person can open it with any Git program, without Mytopus. It is written here without a Git
//! library, because a row of snapshots needs only a small part of Git's format.
//!
//! Every change becomes a new pack, the file in which Git keeps many objects, and then the
//! branch `main` moves on to the new commit. Each file gets its final name only when it is
//! complete and on the disk, and the branch moves last. So a crash leaves the old state or the
//! new one. The next call deletes unfinished files, and goes on with erasing the past if the
//! crash came in the middle of that.
//!
//! The files are only readable by the person: by their permissions on Mac and Linux, and on
//! Windows by the permissions that new files get from the folder they are in.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use sha1::{Digest, Sha1};
use thiserror::Error;

use crate::guard::clean;
use crate::names::{PathProblem, check_brain_path};

const BRANCH: &str = "refs/heads/main";
/// All Git programs respect this lock.
const BRANCH_LOCK: &str = "refs/heads/main.lock";
/// Git programs need it only for a moment, so an older one is left over from a crash.
const LONGEST_LOCK: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 3_000 });
const PACKS: &str = "objects/pack";
/// Unfinished files. What is in here at the start of a call is left over from a crash.
const TEMP: &str = "tmp";
const FOLDERS: [&str; 5] = [PACKS, "objects/info", "refs/heads", "refs/tags", TEMP];
const LOCK: &str = "mytopus.lock";
/// What the next change needs, see [`Last`]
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

/// Smaller packs are always joined with the next change, bigger ones only now and then, and the
/// biggest ones never.
const SMALL_PACK_BYTES: u64 = if cfg!(test) { 100_000 } else { 1 << 20 };
const BIG_PACK_BYTES: u64 = if cfg!(test) { 300_000 } else { 1 << 24 };
/// After this size a new pack is started, because the index of a pack has 31 bits for a place.
const MAX_PACK_BYTES: u64 = if cfg!(test) { 500_000 } else { 1 << 30 };

/// Smaller folders are always written completely, bigger ones as the difference to an older
/// version. Otherwise each change of one small fact would add a list of all facts.
const SMALL_FOLDER_BYTES: usize = 500;
/// The longest list of files in one folder that is read again
const MAX_FOLDER_BYTES: u64 = 1 << 24;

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
    /// Files that are not in `files` count as deleted. The time is in seconds. As long as
    /// something can't be erased that [`rewrite`](Self::rewrite) has to erase, nothing new is
    /// stored, and the error is [`HistoryError::InUse`].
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
        if parent.is_none() && files.is_empty() {
            return Ok(None);
        }
        let mut last = self.last()?;
        last.states.retain(|state| Some(state.commit) == parent);
        let old_packs = self.small_packs()?;
        let mut writer = Writer::new(self, self.known_objects()?);
        for (path, id) in last.bases {
            if let Some(tree) = old_packs.iter().find_map(|pack| pack.tree(&id)) {
                writer.bases.insert(path, (id, tree));
            }
        }
        writer.old_packs = old_packs;
        let tree = writer.add_files(&mut Folder::default(), &BTreeMap::new(), files)?;
        if last.states.iter().any(|state| state.tree == tree) {
            return Ok(None);
        }
        let commit = commit_text(&tree, parent.as_ref(), author, message, unix_time);
        let commit = writer.add(Kind::Commit, &commit)?;
        last.states.insert(0, State { commit, tree });
        last.bases = writer
            .bases
            .iter()
            .map(|(path, (id, _))| (path.clone(), *id))
            .collect();
        writer.finish()?;
        self.write(LAST, &last.to_text())?;
        self.move_branch(parent, commit)?;
        // The change is safe now. If another program has one of these packs open, that does no
        // harm, and the next change deletes them.
        let _ = self.remove_packs(&writer.replaced);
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
        let mut root = Folder::default();
        let mut before = BTreeMap::new();
        let mut last: Option<State> = None;
        for snapshot in snapshots {
            if last.is_none() && snapshot.files.is_empty() {
                continue;
            }
            let tree = writer.add_files(&mut root, &before, &snapshot.files)?;
            before = snapshot.files;
            if last.as_ref().is_some_and(|last| last.tree == tree) {
                continue;
            }
            let commit = commit_text(
                &tree,
                last.as_ref().map(|last| &last.commit),
                &snapshot.author,
                &snapshot.message,
                snapshot.unix_time,
            );
            let commit = writer.add(Kind::Commit, &commit)?;
            last = Some(State { commit, tree });
        }
        writer.finish()?;
        let mut plan = last.map_or(format!("{NOTHING}\n"), |last| last.to_line());
        for pack in &writer.finished {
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
        file.lock()?;
        Ok(file)
    }

    /// Create what is missing, and finish or remove what a crash has left.
    fn repair(&self) -> Result<(), HistoryError> {
        for folder in ["objects", "refs"].into_iter().chain(FOLDERS) {
            let folder = self.dir.join(folder);
            make_folder(&folder)?;
            if fs::symlink_metadata(&folder)?.is_symlink() {
                // Nothing may be changed or deleted in the place to which a link points.
                return Err(HistoryError::OtherUse);
            }
        }
        #[cfg(unix)]
        fs::set_permissions(
            &self.dir,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )?;
        sweep(&self.dir.join(TEMP), &[])?;
        let lock = self.dir.join(BRANCH_LOCK);
        let time = fs::metadata(&lock).and_then(|lock| lock.modified());
        if time.is_ok_and(|time| time.elapsed().is_ok_and(|age| age > LONGEST_LOCK)) {
            remove(&lock)?;
        }
        let config = self.read("config")?.unwrap_or_default();
        if !config.contains("[core]") {
            self.write("config", CONFIG)?;
        }
        let head = self.read("HEAD")?.unwrap_or_default();
        if !head.starts_with("ref: ") && parse_id(head.trim_end()).is_none() {
            self.write("HEAD", HEAD)?;
        }
        let branch = self.read(BRANCH)?;
        if branch.is_some_and(|id| parse_id(id.trim_end()).is_none()) {
            // Without this, a damaged file would cut off the older history.
            match self.last()?.states.first() {
                Some(state) => self.write(BRANCH, &format!("{}\n", hex(&state.commit)))?,
                None => remove(&self.dir.join(BRANCH))?,
            }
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

    /// Let the branch point to another commit.
    fn move_branch(&self, from: Option<Id>, to: Id) -> Result<(), HistoryError> {
        let lock = self.dir.join(BRANCH_LOCK);
        let start = Instant::now();
        let mut file = loop {
            match create(&lock) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    if start.elapsed() > LONGEST_LOCK {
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
        rename(&lock, &self.dir.join(BRANCH))?;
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
        if let Some(folder) = path.parent() {
            sync_folder(folder);
        }
        Ok(())
    }

    fn last(&self) -> io::Result<Last> {
        Ok(Last::from_text(&self.read(LAST)?.unwrap_or_default()))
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
            let places = read_index(&retry(|| fs::read(&index))?).unwrap_or_default();
            known.extend(places.iter().map(|(id, _)| id));
        }
        Ok(known)
    }

    /// The packs that are joined with the next change, because Git gets slow with many packs.
    /// These are the small ones, and each one that is not bigger than all smaller ones together.
    /// So there are never many, and a big one is not written again with every change.
    /// Damaged ones stay as they are, and some of other programs, too.
    fn small_packs(&self) -> io::Result<Vec<OldPack>> {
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
        let packs = packs.into_iter().map(|(_, index)| OldPack::read(index));
        packs.filter_map(Result::transpose).collect()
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

/// What the next change needs to know about the last one. Without it, or with a wrong one, a
/// change only takes more room, or a commit is made in which nothing changed.
#[derive(Default)]
struct Last {
    /// The newest state and the one before it, because the branch still points to the older one
    /// if a crash comes at the wrong moment
    states: Vec<State>,
    /// The paths and the ids of [`Writer::bases`]
    bases: Vec<(String, Id)>,
}

impl Last {
    fn to_text(&self) -> String {
        let states = self.states.iter().map(State::to_line);
        let bases = self.bases.iter();
        states
            .chain(bases.map(|(path, id)| format!("{} {path}\n", hex(id))))
            .collect()
    }

    fn from_text(text: &str) -> Self {
        let mut last = Self::default();
        for line in text.lines() {
            if let Some(state) = State::from_line(line) {
                last.states.push(state);
            } else if let Some((id, path)) = line.split_once(' ')
                && let Some(id) = parse_id(id)
            {
                last.bases.push((path.to_owned(), id));
            }
        }
        last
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

/// The number of an object in a pack that is written as the difference to another one
const DIFFERENCE: u8 = 7;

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

fn commit_text(
    tree: &Id,
    parent: Option<&Id>,
    author: &str,
    message: &str,
    unix_time: i64,
) -> Vec<u8> {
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

/// A folder in the history with all that is in it
#[derive(Default)]
struct Folder {
    files: BTreeMap<String, Id>,
    /// These names end with a slash, because Git sorts them in this way.
    folders: BTreeMap<String, Folder>,
    /// `None` if something in it changed
    id: Option<Id>,
}

impl Folder {
    /// Add, replace or remove a file.
    fn set(&mut self, path: &str, file: Option<Id>) {
        self.id = None;
        match (path.split_once('/'), file) {
            (Some((name, rest)), _) => {
                let name = stored_name(name) + "/";
                let folder = self.folders.entry(name.clone()).or_default();
                folder.set(rest, file);
                // Git has no empty folders.
                if folder.files.is_empty() && folder.folders.is_empty() {
                    self.folders.remove(&name);
                }
            }
            (None, Some(id)) => {
                self.files.insert(stored_name(path), id);
            }
            (None, None) => {
                self.files.remove(&stored_name(path));
            }
        }
    }
}

/// The list of all that is in a folder. The names of folders end with a slash.
fn tree_text(mut entries: Vec<(&str, Id)>) -> Vec<u8> {
    // Git wants the order with the slash, but the names without it.
    entries.sort();
    let mut tree = Vec::new();
    for (name, id) in entries {
        let (mode, name) = match name.strip_suffix('/') {
            Some(name) => ("40000 ", name),
            None => ("100644 ", name),
        };
        for part in [mode.as_bytes(), name.as_bytes(), b"\0", &id] {
            tree.extend_from_slice(part);
        }
    }
    tree
}

/// Puts new objects into packs
struct Writer<'a> {
    history: &'a History,
    /// These objects are already there.
    known: HashSet<Id>,
    /// The first new pack takes over everything from these.
    old_packs: Vec<OldPack>,
    /// The indexes of the old packs that are not needed any more after that
    replaced: Vec<PathBuf>,
    open: Option<Pack>,
    /// The names of the new packs that are complete
    finished: Vec<String>,
    /// The last version of each folder that is completely in the open pack or in an old one.
    /// The paths start and end with a slash.
    bases: BTreeMap<String, (Id, Vec<u8>)>,
}

impl<'a> Writer<'a> {
    fn new(history: &'a History, known: HashSet<Id>) -> Self {
        Self {
            history,
            known,
            old_packs: Vec::new(),
            replaced: Vec::new(),
            open: None,
            finished: Vec::new(),
            bases: BTreeMap::new(),
        }
    }

    /// Store all files and folders, and return the id of the root folder. `root` must have the
    /// files of `before` in it, and has the new ones afterwards.
    fn add_files(
        &mut self,
        root: &mut Folder,
        before: &BTreeMap<String, Vec<u8>>,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Id, HistoryError> {
        let mut before = before.iter().peekable();
        for (path, content) in files {
            while let Some((gone, _)) = before.next_if(|(name, _)| *name < path) {
                root.set(gone, None);
            }
            match before.next_if(|(name, _)| *name == path) {
                Some((_, old)) if old == content => continue,
                Some(_) => {}
                None => check_brain_path(path)
                    .map_err(|problem| HistoryError::Name(path.clone(), problem))?,
            }
            let id = self.add(Kind::Blob, content)?;
            root.set(path, Some(id));
        }
        for (gone, _) in before {
            root.set(gone, None);
        }
        self.add_folder("/", root)
    }

    fn add_folder(&mut self, path: &str, folder: &mut Folder) -> Result<Id, HistoryError> {
        if let Some(id) = folder.id {
            return Ok(id);
        }
        let files = folder.files.iter();
        let mut entries: Vec<(&str, Id)> = files.map(|(name, id)| (name.as_str(), *id)).collect();
        for (name, inner) in &mut folder.folders {
            if let Some((name, _)) = folder.files.get_key_value(name.trim_end_matches('/')) {
                return Err(HistoryError::Clash(name.clone()));
            }
            let id = self.add_folder(&format!("{path}{name}"), inner)?;
            entries.push((name, id));
        }
        let tree = tree_text(entries);
        let id = object_id(Kind::Tree, &tree);
        if self.known.insert(id) {
            self.add_tree(path, id, tree)?;
        }
        folder.id = Some(id);
        Ok(id)
    }

    /// Store the list of all that is in a folder.
    fn add_tree(&mut self, path: &str, id: Id, tree: Vec<u8>) -> io::Result<()> {
        // First, because the bases are gone when a new pack starts.
        self.pack()?;
        if let Some((base, old)) = self.bases.get(path) {
            let steps = difference(old, &tree);
            // The differences get longer and longer. With this limit, they take about as much
            // room as the complete versions between them, and that is the least in total.
            if (steps.len() as u64).pow(2) < 100 * tree.len() as u64 {
                let object = pack_object(DIFFERENCE, base, &steps)?;
                return self.pack()?.add(id, &object);
            }
        }
        let object = pack_object(Kind::Tree as u8, &[], &tree)?;
        self.pack()?.add(id, &object)?;
        if tree.len() > SMALL_FOLDER_BYTES {
            self.bases.insert(path.to_owned(), (id, tree));
        }
        Ok(())
    }

    /// Store a file or a commit.
    fn add(&mut self, kind: Kind, data: &[u8]) -> io::Result<Id> {
        let id = object_id(kind, data);
        if self.known.insert(id) {
            let object = pack_object(kind as u8, &[], data)?;
            self.pack()?.add(id, &object)?;
        }
        Ok(id)
    }

    /// The pack for the next object
    fn pack(&mut self) -> io::Result<&mut Pack> {
        if let Some(full) = self.open.take_if(|pack| pack.size > MAX_PACK_BYTES) {
            self.finished.push(full.finish(self.history)?);
            self.bases.clear();
        }
        match &mut self.open {
            Some(pack) => Ok(pack),
            none => {
                let pack = none.insert(Pack::create(self.history)?);
                for old in self.old_packs.drain(..) {
                    for (id, place) in old.objects {
                        pack.add(id, &old.data[place])?;
                    }
                    self.replaced.push(old.index);
                }
                Ok(pack)
            }
        }
    }

    /// Complete the last pack.
    fn finish(&mut self) -> io::Result<()> {
        if let Some(pack) = self.open.take() {
            self.finished.push(pack.finish(self.history)?);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Packs

/// A pack that is being written
struct Pack {
    file: BufWriter<File>,
    size: u64,
    index: BTreeMap<Id, Place>,
}

/// Where an object starts in a pack, and its checksum
struct Place {
    start: u32,
    crc: u32,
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
            index: BTreeMap::new(),
        })
    }

    /// Add something that comes from [`pack_object`].
    fn add(&mut self, id: Id, object: &[u8]) -> io::Result<()> {
        if let Entry::Vacant(entry) = self.index.entry(id) {
            entry.insert(Place {
                start: u32::try_from(self.size).map_err(io::Error::other)?,
                crc: crc(object),
            });
            self.size += object.len() as u64;
            self.file.write_all(object)?;
        }
        Ok(())
    }

    /// Complete the pack with its index and move both to the other packs. Returns the name.
    fn finish(self, history: &History) -> io::Result<String> {
        let mut file = self.file.into_inner()?;
        file.seek(SeekFrom::Start(8))?;
        write_data(&mut file, &(self.index.len() as u32).to_be_bytes())?;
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
        write_new(&temp.join("index"), &write_index(&self.index, &checksum))?;
        let name = format!("pack-{}", hex(&checksum));
        let packs = history.dir.join(PACKS);
        // In this order, a crash can only leave an index without a pack. Git ignores that.
        rename(&temp.join("index"), &packs.join(format!("{name}.idx")))?;
        rename(&temp.join("pack"), &packs.join(format!("{name}.pack")))?;
        sync_folder(&packs);
        Ok(name)
    }
}

/// A complete pack in memory
struct OldPack {
    index: PathBuf,
    data: Vec<u8>,
    objects: BTreeMap<Id, Range<usize>>,
}

impl OldPack {
    /// `None` if [`split_pack`] can't read it
    fn read(index: PathBuf) -> io::Result<Option<Self>> {
        let data = retry(|| fs::read(index.with_extension("pack")))?;
        let objects = split_pack(&data, &retry(|| fs::read(&index))?);
        Ok(objects.map(|objects| Self {
            index,
            data,
            objects,
        }))
    }

    /// The list of all that is in a folder, if it is completely in this pack
    fn tree(&self, id: &Id) -> Option<Vec<u8>> {
        let object = self.data.get(self.objects.get(id)?.clone())?;
        let start = object.iter().position(|byte| byte & 0x80 == 0)? + 1;
        let mut tree = Vec::new();
        let mut unzip = ZlibDecoder::new(object.get(start..)?).take(MAX_FOLDER_BYTES);
        unzip.read_to_end(&mut tree).ok()?;
        // This is also wrong for all other kinds of objects.
        (object_id(Kind::Tree, &tree) == *id).then_some(tree)
    }
}

/// Bring an object into the form that it has in a pack: the kind, the length, for a
/// [`DIFFERENCE`] the id of the other object, and the zipped data.
fn pack_object(kind: u8, base: &[u8], data: &[u8]) -> io::Result<Vec<u8>> {
    let first = kind << 4 | (data.len() & 15) as u8;
    let mut object = match data.len() >> 4 {
        0 => vec![first],
        rest => [vec![first | 0x80], number(rest)].concat(),
    };
    object.extend(base);
    let mut zip = ZlibEncoder::new(object, Compression::default());
    zip.write_all(data)?;
    zip.finish()
}

/// A number with seven bits in each byte. The highest bit says that one more byte follows.
fn number(mut rest: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while rest > 0x7f {
        bytes.push(rest as u8 | 0x80);
        rest >>= 7;
    }
    bytes.push(rest as u8);
    bytes
}

/// How to make the new version of a folder from the old one, as Git reads it: steps that copy a
/// part of the old version or add new bytes.
fn difference(old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut steps = [number(old.len()), number(new.len())].concat();
    let mut old = tree_entries(old).peekable();
    let mut place = 0;
    let mut copy = 0..0;
    for entry in tree_entries(new) {
        // Both are in the same order, so what comes earlier in the old one is gone.
        while let Some(gone) = old.next_if(|old| *old != entry && comes_before(old, entry)) {
            place += gone.len();
        }
        if old.next_if_eq(&entry).is_some() {
            if copy.end != place {
                add_copy(&mut steps, copy);
                copy = place..place;
            }
            place += entry.len();
            copy.end = place;
        } else {
            add_copy(&mut steps, copy);
            copy = 0..0;
            for part in entry.chunks(0x7f) {
                steps.push(part.len() as u8);
                steps.extend(part);
            }
        }
    }
    add_copy(&mut steps, copy);
    steps
}

fn add_copy(steps: &mut Vec<u8>, part: Range<usize>) {
    for start in part.clone().step_by(1 << 16) {
        // This says: copy, with four bytes for the place and two for the length.
        steps.push(0b1011_1111);
        steps.extend((start as u32).to_le_bytes());
        // The longest part has 1 << 16 bytes, and Git writes that as 0.
        let length = (part.end - start).min(1 << 16);
        steps.extend((length as u16).to_le_bytes());
    }
}

/// Each entry of a folder: the mode and the name, up to a zero byte, and the id
fn tree_entries(mut tree: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let name = tree.iter().position(|&byte| byte == 0)? + 1;
        let (entry, rest) = tree.split_at_checked(name + size_of::<Id>())?;
        tree = rest;
        Some(entry)
    })
}

/// Whether Git sorts one entry of a folder before the other
fn comes_before(one: &[u8], other: &[u8]) -> bool {
    let name = |entry: &[u8]| {
        let is_folder = entry.starts_with(b"4");
        let name = entry.iter().skip_while(|byte| **byte != b' ').skip(1);
        let name = name.take_while(|byte| **byte != 0).copied();
        name.chain(is_folder.then_some(b'/')).collect::<Vec<u8>>()
    };
    name(one) < name(other)
}

fn crc(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(data);
    crc.sum()
}

const INDEX_START: &[u8] = b"\xfftOc\0\0\0\x02";

/// The index of a pack: how many ids start with each byte or a lower one, then the ids, the
/// checksums and the places, all in the order of the ids
fn write_index(places: &BTreeMap<Id, Place>, pack_checksum: &Id) -> Vec<u8> {
    let mut counts = [0; 256];
    for id in places.keys() {
        counts[usize::from(id[0])] += 1;
    }
    let mut index = INDEX_START.to_vec();
    let mut sum = 0_u32;
    for count in counts {
        sum += count;
        index.extend(sum.to_be_bytes());
    }
    index.extend(places.keys().flatten());
    index.extend(places.values().flat_map(|place| place.crc.to_be_bytes()));
    index.extend(places.values().flat_map(|place| place.start.to_be_bytes()));
    index.extend(pack_checksum);
    let checksum: Id = Sha1::digest(&index).into();
    index.extend(checksum);
    index
}

/// `None` if the index is damaged or has another format
fn read_index(index: &[u8]) -> Option<Vec<(Id, Place)>> {
    let (counts, rest) = index
        .strip_prefix(INDEX_START)?
        .split_first_chunk::<1024>()?;
    let count = u32::from_be_bytes(*counts.last_chunk()?) as usize;
    let (ids, rest) = rest.split_at_checked(count.checked_mul(20)?)?;
    let (crcs, rest) = rest.split_at_checked(count.checked_mul(4)?)?;
    let (starts, _) = rest.split_at_checked(count.checked_mul(4)?)?;
    let numbers = crcs.as_chunks().0.iter().zip(starts.as_chunks().0);
    let places = numbers.map(|(crc, start)| Place {
        start: u32::from_be_bytes(*start),
        crc: u32::from_be_bytes(*crc),
    });
    Some(ids.as_chunks().0.iter().copied().zip(places).collect())
}

/// Find all objects in a pack. `None` if the pack or its index is damaged, or if an object is
/// written as a difference to another one in a way that is only right at the same place.
fn split_pack(pack: &[u8], index: &[u8]) -> Option<BTreeMap<Id, Range<usize>>> {
    let mut places = read_index(index)?;
    places.sort_unstable_by_key(|(_, place)| place.start);
    // There is a checksum at the end.
    let end = pack.len().checked_sub(size_of::<Id>())?;
    let ends = places.iter().skip(1).map(|(_, next)| next.start as usize);
    places
        .iter()
        .zip(ends.chain([end]))
        .map(|((id, place), end)| {
            let range = place.start as usize..end;
            let object = pack.get(range.clone())?;
            let kind = object.first()? >> 4 & 7;
            let is_right = matches!(kind, 1..=4 | DIFFERENCE) && crc(object) == place.crc;
            is_right.then_some((*id, range))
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
    retry(|| private_file().create_new(true).open(path))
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
        for _ in 0..80 {
            let state = Files::from([("photo.jpg".into(), random(15_000))]);
            record(temp.path(), &state).unwrap();
            most = most.max(history.indexes().unwrap().len());
        }
        // 1,200,000 bytes, and no pack with 300,000 is written again
        assert!((3..9).contains(&most), "{most}");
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
            let mut index = BTreeMap::new();
            for content in &contents.iter().collect::<HashSet<_>>() {
                let start = pack.len() as u32;
                let object = pack_object(Kind::Blob as u8, &[], content).unwrap();
                pack.extend(&object);
                index.insert(object_id(Kind::Blob, content), Place { start, crc: crc(&object) });
            }
            let count = index.len();
            let index = write_index(&index, &Id::default());
            pack.extend([0; 20]);
            let split = |index: &[u8], pack: &[u8]| Some(split_pack(pack, index)?.len());
            prop_assert_eq!(split(&index, &pack), Some(count));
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

    fn random(count: usize) -> Vec<u8> {
        let mut bytes = vec![0; count];
        getrandom::fill(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn big_folders_stay_small_in_the_history() {
        let temp = TempDir::new().unwrap();
        let history = History::open(temp.path()).unwrap();
        let name = |number: usize| format!("facts/The title of fact {number:04}.md");
        let mut state: Files = (0..1500).map(|n| (name(n), vec![n as u8])).collect();
        let mut snapshots = vec![snapshot(&state, "x")];
        for round in 0..20 {
            // At the start, in the middle and at the end, sometimes several at once
            for place in (0..=round % 4).map(|n| (n * 700 + round * 73) % 1500) {
                match round % 3 {
                    0 => state.insert(name(place), random(20)),
                    1 => state.remove(&name(place)),
                    _ => state.insert(format!("{}b.md", name(place)), random(20)),
                };
            }
            snapshots.push(snapshot(&state, "x"));
        }
        for way in ["changes", "rewrite"] {
            if way == "changes" {
                for snapshot in &snapshots {
                    record(temp.path(), &snapshot.files).unwrap();
                }
            } else {
                history.rewrite(snapshots.clone()).unwrap();
            }
            let files = read_folder(&temp.path().join(PACKS)).into_values();
            let size: usize = files.map(|file| file.len()).sum();
            // It would be more than 900,000 if each change had a complete list of the files.
            assert!(size < 300_000, "{way}: {size}");
            if has_git() {
                assert_healthy(temp.path());
                assert_eq!(trees(temp.path()).len(), 21);
                let names = git(temp.path(), &["ls-tree", "-r", "-z", "--name-only", "main"]);
                assert!(names.split_terminator('\0').eq(state.keys()));
            }
        }
    }

    #[test]
    fn big_histories_get_several_packs() {
        let temp = TempDir::new().unwrap();
        let history = History::open(temp.path()).unwrap();
        let mut state = Files::new();
        let mut snapshots = Vec::new();
        for round in 0..12 {
            state.insert(format!("facts/{round}.md"), random(100));
            state.insert(format!("photos/{round}.jpg"), random(30_000));
            state.insert("both.bin".into(), random(80_000));
            record(temp.path(), &state).unwrap();
            snapshots.push(snapshot(&state, "x"));
        }
        for way in ["changes", "rewrite"] {
            if way == "rewrite" {
                history.rewrite(snapshots.clone()).unwrap();
            }
            assert!(history.indexes().unwrap().len() >= 3);
            if has_git() {
                assert_healthy(temp.path());
                assert_eq!(trees(temp.path()).len(), 12);
                assert_eq!(clone(temp.path()), state);
            }
        }
    }

    /// Make a link to a folder. On Windows, not everybody may make a real one.
    fn link(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        output(
            Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(link.components().collect::<PathBuf>())
                .arg(target),
        );
    }

    #[test]
    fn deletes_nothing_behind_a_link() {
        let temp = TempDir::new().unwrap();
        let photos = temp.path().join("photos");
        fs::create_dir(&photos).unwrap();
        fs::write(photos.join("a.jpg"), "1").unwrap();
        fs::write(photos.join("b.jpg"), "2").unwrap();
        let dir = temp.path().join("history.git");
        let one = files(&[("a.md", "1")]);
        record(&dir, &one).unwrap();
        for name in ["refs/heads/old", "old"] {
            link(&photos, &dir.join(name));
        }
        let history = History::open(&dir).unwrap();
        history.rewrite([snapshot(&one, "x")]).unwrap();
        assert!(!dir.join("old").exists() && !dir.join("refs/heads/old").exists());
        assert_eq!(read_folder(&photos).len(), 2);

        for name in [TEMP, "objects"] {
            let real = dir.join("real");
            fs::rename(dir.join(name), &real).unwrap();
            link(&photos, &dir.join(name));
            let error = history.record(&one, "Anna", "x", NOW).unwrap_err();
            assert!(matches!(error, HistoryError::OtherUse));
            assert_eq!(read_folder(&photos).len(), 2);
            fs::remove_dir(dir.join(name))
                .or_else(|_| fs::remove_file(dir.join(name)))
                .unwrap();
            fs::rename(&real, dir.join(name)).unwrap();
        }
        assert_eq!(record(&dir, &one), None);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_person_can_read_it() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new().unwrap();
        let dir = temp.path().join("history.git");
        record(&dir, &files(&[("a.md", "1")])).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        for name in read_folder(&dir).into_keys() {
            assert_eq!(mode(&dir.join(&name)), 0o600, "{name}");
            assert_eq!(mode(dir.join(&name).parent().unwrap()), 0o700, "{name}");
        }
    }

    /// Does what Git does with a [`difference`].
    fn follow(steps: &[u8], old: &[u8]) -> Vec<u8> {
        let mut steps = steps.iter().copied();
        let mut number = || {
            let mut number = 0;
            for shift in (0..).step_by(7) {
                let byte = steps.next().unwrap();
                number |= usize::from(byte & 0x7f) << shift;
                if byte < 0x80 {
                    break;
                }
            }
            number
        };
        assert_eq!(number(), old.len());
        let length = number();
        let mut new = Vec::new();
        while let Some(step) = steps.next() {
            if step == 0b1011_1111 {
                let [a, b, c, d, e, f] = std::array::from_fn(|_| steps.next().unwrap());
                let start = u32::from_le_bytes([a, b, c, d]) as usize;
                let length = match u16::from_le_bytes([e, f]) {
                    0 => 1 << 16,
                    length => usize::from(length),
                };
                new.extend(&old[start..start + length]);
            } else {
                assert!((1..0x80).contains(&step));
                new.extend(steps.by_ref().take(step.into()));
            }
        }
        assert_eq!(new.len(), length);
        new
    }

    proptest! {
        #[test]
        fn differences_lead_to_the_new_version(
            old in prop::collection::btree_map("[ab.-]{1,3}/?|[xyz]{100,150}", 0..3_u8, 0..30),
            changes in prop::collection::btree_map("[ab.-]{1,3}/?", 0..4_u8, 0..9),
        ) {
            let mut new = old.clone();
            for (name, id) in changes {
                match id {
                    3 => new.remove(&name),
                    id => new.insert(name, id),
                };
            }
            let [old, new] = [old, new].map(|entries| {
                tree_text(entries.iter().map(|(name, id)| (name.as_str(), [*id; 20])).collect())
            });
            prop_assert_eq!(follow(&difference(&old, &new), &old), new);
        }
    }
}
