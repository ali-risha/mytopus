//! Reads the databases of other programs without getting in their way.
//!
//! An agent may be using its database at this moment. Mytopus must not lock it, change it, repair
//! it or leave files next to it. What is safe depends on the files beside the database:
//!
//! * `-wal` and `-shm`: the agent is running, or it crashed. SQLite is made for this case. It
//!   shows one fixed state, while the agent can go on writing. The `-shm` file, which SQLite
//!   normally writes to, is opened for reading only.
//! * No `-wal`: all data is in the database itself. It is read without any locks, like a file
//!   that never changes. If it did change in the meantime, it is read again.
//! * Only `-wal`: SQLite would have to create an `-shm` file. So both files are copied to a
//!   private folder and read there.
//! * A `-journal` in use: the agent is in the middle of a change. Mytopus waits a moment.

use std::collections::HashMap;
use std::fmt::Write;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags, Params, Row};
use serde_json::Value;
use tempfile::TempDir;

use super::{files, lines, time};
use crate::AgentError;

/// How often to try, and the pause before the second try. Each further pause is longer. All in
/// all, that is about three seconds.
const TRIES: u32 = 6;
const PAUSE: Duration = Duration::from_millis(50);
/// From this try on, a database that can't be read beside the agent is copied instead.
const COPY_FROM: u32 = 3;

/// Largest database that is copied. Every chat that is read needs a new copy, so that must not
/// take long.
const MOST_COPIED: u64 = 256 * 1024 * 1024;

/// Longest time for one visit to a database. Even one with many gigabytes needs only a few
/// seconds. But a database can be built so that a query would go on for years.
const LONGEST_VISIT: Duration = Duration::from_secs(5 * 60);

/// Largest single value that is read, in bytes. A message with pictures in it can be large.
const LARGEST_VALUE: usize = 64 * 1024 * 1024;
/// Longest id, in bytes. The ids of all chats are in memory at the same time.
const LONGEST_ID: usize = 800;
/// Most chats that are looked at in one database.
pub const MOST_CHATS: usize = 200_000;

const HEADER: &[u8] = b"SQLite format 3\0";
const JOURNAL_IN_USE: &[u8] = &[0xD9, 0xD5, 0x05, 0xF9, 0x20, 0xA1, 0x63, 0xD7];

/// Reads from a database inside the agent's folder `base`. `work` sees one fixed state of it. It
/// can be called more than once, if the agent changed something in the meantime.
pub fn read<T>(
    base: &Path,
    path: &Path,
    work: impl Fn(&Database) -> rusqlite::Result<T>,
) -> Result<T, AgentError> {
    let mut last_error = None;
    for attempt in 0..TRIES {
        thread::sleep(PAUSE * attempt * attempt);
        let state = State::of(base, path)?;
        let way = match state.way() {
            Way::Shared if attempt >= COPY_FROM => Way::Copy,
            way => way,
        };
        let result = match way {
            Way::Wait => continue,
            Way::Shared => Database::shared(path).and_then(|database| database.run(&work)),
            Way::Alone => Database::alone(path).and_then(|database| database.run(&work)),
            Way::Copy => {
                let folder = copy(path, &state)?;
                Database::copied(folder.path()).and_then(|database| database.run(&work))
            }
        };
        // Beside a running agent, SQLite itself takes care that the state is fixed.
        if way != Way::Shared && State::of(base, path)? != state {
            continue;
        }
        match result {
            Ok(found) => return Ok(found),
            Err(error) if way != Way::Shared || is_damage(&error) => {
                return Err(explain(path, &error));
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(match last_error {
        Some(error) => explain(path, &error),
        None => busy(path),
    })
}

/// How to read a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Shared,
    Alone,
    Copy,
    Wait,
}

/// What can be seen of a database from outside. As long as it stays the same, nothing was
/// written.
#[derive(Debug, PartialEq, Eq)]
struct State {
    /// The first 100 bytes, with a counter that goes up with every change.
    header: Vec<u8>,
    size: u64,
    stamp: Option<String>,
    /// Size, stamp and header of the `-wal` file.
    wal: Option<(u64, Option<String>, Vec<u8>)>,
    has_shm: bool,
    journal_in_use: bool,
}

impl State {
    fn of(base: &Path, path: &Path) -> Result<Self, AgentError> {
        let size = files::check(base, path)?.len();
        let header = start_of(path, 100)?;
        if !header.is_empty() && !header.starts_with(HEADER) {
            return Err(files::unknown(path, "it is not a database"));
        }
        let wal = beside(path, "-wal");
        let wal = match size_of(&wal)? {
            Some(size) => Some((size, files::stamp(&wal), start_of(&wal, 32)?)),
            None => None,
        };
        let journal = beside(path, "-journal");
        let journal_in_use =
            size_of(&journal)?.is_some() && start_of(&journal, 8)? == JOURNAL_IN_USE;
        Ok(Self {
            header,
            size,
            stamp: files::stamp(path),
            wal,
            has_shm: size_of(&beside(path, "-shm"))?.is_some(),
            journal_in_use,
        })
    }

    fn way(&self) -> Way {
        match &self.wal {
            _ if self.journal_in_use => Way::Wait,
            Some(_) if self.has_shm => Way::Shared,
            Some((size, ..)) if *size > 0 => Way::Copy,
            _ => Way::Alone,
        }
    }
}

/// The path of a file that SQLite keeps beside a database.
pub fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    PathBuf::from(name)
}

/// The size of a file beside a database, or nothing if it is not there. A link would make SQLite
/// read a file that has nothing to do with the agent.
fn size_of(path: &Path) -> Result<Option<u64>, AgentError> {
    match fs::symlink_metadata(path) {
        Ok(data) if data.is_file() => Ok(Some(data.len())),
        Ok(data) if data.file_type().is_symlink() => Err(AgentError::Link(path.to_path_buf())),
        Ok(_) => Err(files::unknown(path, "it is not a file")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(files::io_error(path, e)),
    }
}

/// The first bytes of a file. A file that is gone by now has none.
fn start_of(path: &Path, count: u64) -> Result<Vec<u8>, AgentError> {
    let mut start = Vec::new();
    match File::open(path).and_then(|file| file.take(count).read_to_end(&mut start)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(files::io_error(path, e)),
        _ => Ok(start),
    }
}

/// Copies a database and its `-wal` file to a folder that only this person can open. The folder
/// disappears as soon as it is no longer used.
fn copy(path: &Path, state: &State) -> Result<TempDir, AgentError> {
    let wal_size = state.wal.as_ref().map_or(0, |(size, ..)| *size);
    if state.size.saturating_add(wal_size) > MOST_COPIED {
        let why = "the agent was not closed properly, and the file is too large to copy. Please \
                   start and close the agent once";
        return Err(files::io_error(path, io::Error::other(why)));
    }
    let copy = || {
        let folder = private_folder()?;
        // In this order the copy always fits together: what the agent moves from the `-wal` file
        // to the database in the meantime is still in the `-wal` file.
        for (from, to) in [
            (path.to_path_buf(), folder.path().join(COPY)),
            (
                beside(path, "-wal"),
                beside(&folder.path().join(COPY), "-wal"),
            ),
        ] {
            io::copy(
                &mut File::open(from)?.take(MOST_COPIED),
                &mut File::create(to)?,
            )?;
        }
        Ok(folder)
    };
    copy().map_err(|e| files::io_error(path, e))
}

const COPY: &str = "copy.db";

fn private_folder() -> io::Result<TempDir> {
    let mut folder = tempfile::Builder::new();
    folder.prefix("mytopus-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        folder.permissions(fs::Permissions::from_mode(0o700));
    }
    folder.tempdir()
}

/// Whether the content of the database is the problem, so that trying again does not help.
fn is_damage(error: &rusqlite::Error) -> bool {
    !matches!(
        error.sqlite_error_code(),
        Some(
            ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::ReadOnly
                | ErrorCode::CannotOpen
                | ErrorCode::SystemIoFailure
                | ErrorCode::FileLockingProtocolFailed
        )
    )
}

fn explain(path: &Path, error: &rusqlite::Error) -> AgentError {
    let why = match error.sqlite_error_code() {
        Some(ErrorCode::OperationInterrupted) => "reading the database takes far too long",
        _ if is_damage(error) => "the database is damaged or was made by an unknown version",
        _ => return busy(path),
    };
    files::unknown(path, why)
}

fn busy(path: &Path) -> AgentError {
    let why = "the agent is busy with it, or it stopped in the middle of a change. Please try \
               again later, or start and close the agent once";
    files::io_error(path, io::Error::new(ErrorKind::ResourceBusy, why))
}

/// An open database.
pub struct Database {
    connection: Connection,
}

impl Database {
    /// Beside a running agent.
    fn shared(path: &Path) -> rusqlite::Result<Self> {
        Self::open(
            path,
            "mode=ro&readonly_shm=1",
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
    }

    /// While nobody else uses it.
    fn alone(path: &Path) -> rusqlite::Result<Self> {
        Self::open(
            path,
            "mode=ro&immutable=1",
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
    }

    /// The private copy, where SQLite may do what it needs to.
    fn copied(folder: &Path) -> rusqlite::Result<Self> {
        Self::open(
            &folder.join(COPY),
            "mode=rw",
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
    }

    fn open(path: &Path, parameters: &str, flags: OpenFlags) -> rusqlite::Result<Self> {
        let flags = flags | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(address(path, parameters)?, flags)?;
        connection.busy_timeout(Duration::from_millis(500))?;
        // When the last program closes a database, SQLite tidies up. That is the agent's job.
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        // A hostile database must not be able to run anything.
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
        connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
        connection.pragma_update(None, "cell_size_check", true)?;
        connection.pragma_update(None, "query_only", true)?;
        Ok(Self { connection })
    }

    /// Runs `work` in one transaction, so that all its queries see the same state.
    fn run<T>(&self, work: impl Fn(&Self) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
        let _transaction = self.connection.unchecked_transaction()?;
        self.within(LONGEST_VISIT, work)
    }

    /// Runs `work`, but stops its queries when the time is over.
    fn within<T>(
        &self,
        time: Duration,
        work: impl Fn(&Self) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let query = self.connection.get_interrupt_handle();
        let (working, end) = mpsc::channel::<()>();
        thread::scope(|scope| {
            let watch = move || {
                let mut pause = time;
                // This only stops the query that runs at this moment, so it is repeated.
                while end.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
                    query.interrupt();
                    pause = PAUSE;
                }
            };
            // If the computer can't start one more thread, the work is done without a limit.
            let _ = thread::Builder::new().spawn_scoped(scope, watch);
            let result = work(self);
            drop(working);
            result
        })
    }

    /// The columns of a table, or none if there is no such table. Agents add columns over time,
    /// so readers ask before they use one.
    pub fn columns(&self, table: &str) -> rusqlite::Result<Columns> {
        let mut names = Vec::new();
        // Other things that look like tables would run code from the database.
        let is_table = "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1
                        AND sql NOT LIKE 'create virtual%'";
        if self.one(is_table, [table], |_| Ok(()))?.is_some() {
            let columns = "SELECT name FROM pragma_table_info(?1)";
            self.each(columns, [table], |row| {
                names.extend(text(row, 0));
                Ok(())
            })?;
        }
        Ok(Columns(names))
    }

    /// Whether a table has these columns, and values can be looked up by `key`. In a table that
    /// was made to waste time, SQLite would have to go through all rows each time.
    pub fn is_store(&self, table: &str, key: &str, value: &str) -> rusqlite::Result<bool> {
        if !self.columns(table)?.have(&[key, value]) {
            return Ok(false);
        }
        let index =
            "SELECT 1 FROM pragma_index_list(?1) AS list, pragma_index_info(list.name) AS part
                     WHERE list.\"unique\" = 1 AND list.partial = 0
                     AND part.seqno = 0 AND part.name = ?2";
        Ok(self.one(index, [table, key], |_| Ok(()))?.is_some())
    }

    /// Whether nothing was ever stored in it.
    pub fn is_empty(&self) -> rusqlite::Result<bool> {
        let first = self.one("SELECT 1 FROM sqlite_schema", [], |_| Ok(()))?;
        Ok(first.is_none())
    }

    /// For each chat that has rows in a table, a text that changes when these rows change: how
    /// many there are, the newest one, and what `more` adds, as pairs of an SQL function and a
    /// column. A column that this version of the table does not have is passed over.
    pub fn counts(
        &self,
        table: &str,
        chat: &str,
        more: &[(&str, &str)],
    ) -> rusqlite::Result<HashMap<String, String>> {
        let columns = self.columns(table)?;
        let mut counts = HashMap::new();
        if !columns.have(&[chat]) {
            return Ok(counts);
        }
        let mut values = "count(*), max(rowid)".to_string();
        for (function, column) in more.iter().filter(|(_, column)| columns.have(&[column])) {
            // Writing to a string can't fail.
            let _ = write!(values, ", {function}(\"{column}\")");
        }
        let query = format!(
            "SELECT {}, {values} FROM \"{table}\" GROUP BY \"{chat}\" LIMIT {MOST_CHATS}",
            columns.id(chat)
        );
        self.each(&query, [], |row| {
            if let Some(chat) = text(row, 0) {
                counts.insert(chat, stamp(row));
            }
            Ok(())
        })?;
        Ok(counts)
    }

    /// Runs a query and hands over each row.
    pub fn each(
        &self,
        query: &str,
        parameters: impl Params,
        mut take: impl FnMut(&Row<'_>) -> rusqlite::Result<()>,
    ) -> rusqlite::Result<()> {
        let mut statement = self.connection.prepare_cached(query)?;
        let mut rows = statement.query(parameters)?;
        while let Some(row) = rows.next()? {
            take(row)?;
        }
        Ok(())
    }

    /// Runs a query for one row, or nothing if there is none.
    pub fn one<T>(
        &self,
        query: &str,
        parameters: impl Params,
        take: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Option<T>> {
        let mut statement = self.connection.prepare_cached(query)?;
        let mut rows = statement.query(parameters)?;
        rows.next()?.map(take).transpose()
    }
}

/// The columns that a table has in this version of the agent.
#[derive(Debug)]
pub struct Columns(Vec<String>);

impl Columns {
    /// Whether the table has all these columns.
    pub fn have(&self, names: &[&str]) -> bool {
        names
            .iter()
            .all(|name| self.0.iter().any(|own| own == name))
    }

    /// SQL for a column. It gives `NULL` if this version of the table has no such column, or if
    /// a value is too large to be read safely.
    pub fn get(&self, name: &str) -> String {
        match self.have(&[name]) {
            true => limited(&format!("\"{name}\"")),
            false => "NULL".to_string(),
        }
    }

    /// SQL for a column with ids. It gives `NULL` instead of a value that is too long for that.
    pub fn id(&self, name: &str) -> String {
        match self.have(&[name]) {
            true => id(&format!("\"{name}\"")),
            false => "NULL".to_string(),
        }
    }
}

/// SQL that gives `NULL` instead of a value that is too large to be read safely.
pub fn limited(value: &str) -> String {
    at_most(LARGEST_VALUE, value)
}

/// SQL that gives `NULL` instead of a value that is too long for an id.
pub fn id(value: &str) -> String {
    at_most(LONGEST_ID, value)
}

fn at_most(bytes: usize, value: &str) -> String {
    format!("CASE WHEN octet_length({value}) <= {bytes} THEN {value} END")
}

/// The path as SQLite wants it when there are parameters. Everything unusual is written as a
/// number, so that no character of a folder name can become a parameter.
fn address(path: &Path, parameters: &str) -> rusqlite::Result<String> {
    // Windows only opens long paths in a special form, which this function gives.
    let long = cfg!(windows) && path.as_os_str().len() > 200;
    let full = match long {
        true => fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        false => path.to_path_buf(),
    };
    let text = full
        .to_str()
        .ok_or_else(|| rusqlite::Error::InvalidPath(full.clone()))?;
    let mut address = "file:".to_string();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() {
            address.push(char::from(byte));
        } else {
            // Writing to a string can't fail.
            let _ = write!(address, "%{byte:02X}");
        }
    }
    address.push('?');
    address.push_str(parameters);
    Ok(address)
}

/// The text in a column. Damaged letters are replaced.
pub fn text(row: &Row<'_>, column: usize) -> Option<String> {
    match row.get_ref(column).ok()? {
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
        _ => None,
    }
}

/// The JSON in a column.
pub fn json(row: &Row<'_>, column: usize) -> Option<Value> {
    match row.get_ref(column).ok()? {
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => lines::parse(bytes),
        _ => None,
    }
}

/// The number in a column.
pub fn number(row: &Row<'_>, column: usize) -> Option<f64> {
    match row.get_ref(column).ok()? {
        ValueRef::Integer(number) => Some(number as f64),
        ValueRef::Real(number) => Some(number),
        _ => None,
    }
}

/// The time in a column, however it is written.
pub fn time_of(row: &Row<'_>, column: usize) -> Option<String> {
    match number(row, column) {
        Some(number) => time::from_number(number),
        None => time::from_text(&text(row, column)?),
    }
}

/// Everything in a row as one text, for a stamp.
pub fn stamp(row: &Row<'_>) -> String {
    let mut stamp = String::new();
    let mut column = 0;
    while let Ok(value) = row.get_ref(column) {
        // Writing to a string can't fail.
        let _ = match value {
            ValueRef::Null => write!(stamp, "-,"),
            ValueRef::Integer(number) => write!(stamp, "{number},"),
            ValueRef::Real(number) => write!(stamp, "{number},"),
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
                write!(stamp, "{},", files::fingerprint(bytes))
            }
        };
        column += 1;
    }
    stamp
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, ChildStdin, Command, Stdio};

    use super::*;

    const VARIABLE: &str = "MYTOPUS_TEST_DATABASE";

    /// Plays the agent, in a process of its own. Only that shows how two programs get along,
    /// because inside one process SQLite shares its locks.
    #[test]
    fn agent() {
        let Ok(path) = std::env::var(VARIABLE) else {
            return;
        };
        let connection = Connection::open(path).unwrap();
        for line in io::stdin().lines() {
            match line.unwrap().as_str() {
                "close" => break,
                "crash" => std::process::exit(0),
                sql => connection.execute_batch(sql).unwrap(),
            }
            println!("done");
        }
        drop(connection);
        println!("done");
    }

    struct Agent {
        process: Child,
        input: ChildStdin,
        output: BufReader<std::process::ChildStdout>,
    }

    impl Agent {
        fn start(path: &Path) -> Self {
            let mut process = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "chats::database::tests::agent", "--nocapture"])
                .env(VARIABLE, path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            Self {
                input: process.stdin.take().unwrap(),
                output: BufReader::new(process.stdout.take().unwrap()),
                process,
            }
        }

        fn send(&mut self, line: &str) {
            io::Write::write_all(&mut self.input, format!("{line}\n").as_bytes()).unwrap();
        }

        fn run(&mut self, sql: &str) {
            self.send(sql);
            let mut line = String::new();
            while !line.ends_with("done\n") {
                line.clear();
                assert!(self.output.read_line(&mut line).unwrap() > 0, "{sql}");
            }
        }

        fn end(mut self, how: &str) {
            self.send(how);
            assert!(self.process.wait().unwrap().success());
        }
    }

    fn values(path: &Path) -> Result<Vec<String>, AgentError> {
        read(path.parent().unwrap(), path, |database| {
            let mut found = Vec::new();
            if database.columns("t")?.have(&["x"]) {
                database.each("SELECT x FROM t ORDER BY rowid", [], |row| {
                    found.extend(text(row, 0));
                    Ok(())
                })?;
            }
            Ok(found)
        })
    }

    /// Names, sizes and content of all files in a folder, except for the `-shm` file, in which
    /// SQLite keeps nothing but locks and an index.
    fn content(folder: &Path) -> Vec<(String, Vec<u8>)> {
        files::entries(folder)
            .into_iter()
            .map(|entry| {
                let is_shm = entry.name.ends_with("-shm");
                let bytes = if is_shm {
                    Vec::new()
                } else {
                    fs::read(entry.path).unwrap()
                };
                (entry.name, bytes)
            })
            .collect()
    }

    #[test]
    fn a_running_agent_is_not_disturbed() {
        let folder = tempfile::tempdir().unwrap();
        // Windows allows no question mark in a name.
        let odd = if cfg!(windows) { ";" } else { "?" };
        let path = folder
            .path()
            .join(format!("agent's 100% ünï{odd}mode=rwc&#.db"));
        let mut agent = Agent::start(&path);
        agent.run("PRAGMA journal_mode = wal; PRAGMA busy_timeout = 0; CREATE TABLE t(x);");
        agent.run("INSERT INTO t VALUES ('one');");
        let before = content(folder.path());
        assert_eq!(before.len(), 3);
        assert_eq!(values(&path).unwrap(), ["one"]);
        assert_eq!(content(folder.path()), before);

        // The agent writes while Mytopus reads, and even tidies up.
        let agent = std::cell::RefCell::new(agent);
        let seen = read(folder.path(), &path, |database| {
            let count = || database.one("SELECT count(*) FROM t", [], |row| row.get::<_, i64>(0));
            let first = count()?;
            agent.borrow_mut().run("INSERT INTO t VALUES ('two');");
            agent.borrow_mut().run("PRAGMA wal_checkpoint(PASSIVE);");
            Ok((first, count()?))
        });
        assert_eq!(seen.unwrap(), (Some(1), Some(1)));
        assert_eq!(values(&path).unwrap(), ["one", "two"]);

        let mut agent = agent.into_inner();
        agent.run("PRAGMA wal_checkpoint(TRUNCATE);");
        assert_eq!(values(&path).unwrap(), ["one", "two"]);
        agent.run("INSERT INTO t VALUES ('three');");
        assert_eq!(values(&path).unwrap(), ["one", "two", "three"]);

        agent.end("close");
        let after = content(folder.path());
        assert_eq!(
            after.len(),
            1,
            "{:?}",
            after.iter().map(|f| &f.0).collect::<Vec<_>>()
        );
        assert_eq!(values(&path).unwrap(), ["one", "two", "three"]);
        assert_eq!(content(folder.path()), after);
    }

    #[test]
    fn a_crashed_agent_loses_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.db");
        let mut agent = Agent::start(&path);
        agent.run(
            "PRAGMA journal_mode = wal; CREATE TABLE t(x); INSERT INTO t VALUES ('in the log');",
        );
        agent.end("crash");
        let before = content(folder.path());
        assert_eq!(before.len(), 3);
        assert_eq!(values(&path).unwrap(), ["in the log"]);
        assert_eq!(content(folder.path()), before);

        // Without the `-shm` file, the database can only be read as a copy.
        fs::remove_file(beside(&path, "-shm")).unwrap();
        let before = content(folder.path());
        assert_eq!(State::of(folder.path(), &path).unwrap().way(), Way::Copy);
        assert_eq!(values(&path).unwrap(), ["in the log"]);
        assert_eq!(content(folder.path()), before);
    }

    #[test]
    fn a_change_in_the_middle_of_reading_is_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("old mode.db");
        let mut agent = Agent::start(&path);
        agent.run("CREATE TABLE t(x); INSERT INTO t VALUES ('one');");
        let agent = std::cell::RefCell::new(agent);
        let rounds = std::cell::Cell::new(0);
        let found = read(folder.path(), &path, |database| {
            let sql = "SELECT count(*) FROM t";
            let count = database.one(sql, [], |row| row.get::<_, i64>(0))?;
            rounds.set(rounds.get() + 1);
            if rounds.get() == 1 {
                agent.borrow_mut().run("INSERT INTO t VALUES ('two');");
            }
            Ok(count)
        });
        assert_eq!((found.unwrap(), rounds.get()), (Some(2), 2));

        // In the middle of a change, there is nothing to rely on.
        let mut agent = agent.into_inner();
        agent.run("PRAGMA cache_size = 1; PRAGMA cache_spill = 1; BEGIN IMMEDIATE;");
        for _ in 0..20 {
            agent.run("INSERT INTO t VALUES (hex(randomblob(4000)));");
        }
        assert_eq!(State::of(folder.path(), &path).unwrap().way(), Way::Wait);
        let error = values(&path).unwrap_err();
        assert!(
            error.to_string().contains("the agent is busy with it"),
            "{error}"
        );
        agent.run("ROLLBACK;");
        assert_eq!(values(&path).unwrap(), ["one", "two"]);
        agent.end("close");
    }

    #[test]
    fn long_paths_work() {
        let folder = tempfile::tempdir().unwrap();
        let short = folder.path().join("a.db");
        let connection = Connection::open(&short).unwrap();
        connection
            .execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES ('far away');")
            .unwrap();
        drop(connection);
        let deep = folder.path().join(["long folder name قاعدة"; 12].join("/"));
        fs::create_dir_all(&deep).unwrap();
        fs::copy(&short, deep.join("a.db")).unwrap();
        assert_eq!(values(&deep.join("a.db")).unwrap(), ["far away"]);
    }

    #[test]
    fn what_is_no_database_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.db");
        fs::write(&path, "just a text").unwrap();
        assert!(
            values(&path)
                .unwrap_err()
                .to_string()
                .contains("not a database")
        );
        fs::write(&path, [HEADER, &[7; 5_000]].concat()).unwrap();
        assert!(matches!(values(&path), Err(AgentError::Unknown { .. })));
        fs::write(&path, "").unwrap();
        assert_eq!(values(&path).unwrap(), Vec::<String>::new());
        fs::remove_file(&path).unwrap();
        assert!(matches!(values(&path), Err(AgentError::Io { .. })));
        fs::create_dir(&path).unwrap();
        assert!(matches!(values(&path), Err(AgentError::Unknown { .. })));
    }

    #[test]
    fn only_real_tables_count() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE real(x, \"long name\", made AS (x || 'a'));
                 CREATE VIEW endless AS
                 WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x FROM n) SELECT x FROM n;
                 INSERT INTO real(x) VALUES (zeroblob(70000000)), ('small');",
            )
            .unwrap();
        drop(connection);
        let found = read(folder.path(), &path, |database| {
            assert!(!database.columns("endless")?.have(&["x"]));
            assert!(!database.columns("nothing")?.have(&["x"]));
            let columns = database.columns("real")?;
            assert!(columns.have(&["x", "long name"]));
            assert!(!columns.have(&["made"]));
            let mut found = Vec::new();
            let query = format!(
                "SELECT {}, {} FROM real",
                columns.get("x"),
                columns.get("y")
            );
            database.each(&query, [], |row| {
                found.push((text(row, 0), text(row, 1)));
                Ok(())
            })?;
            Ok(found)
        });
        assert_eq!(
            found.unwrap(),
            [(None, None), (Some("small".to_string()), None)]
        );
    }

    #[test]
    fn a_query_without_end_is_stopped() {
        let connection = Connection::open_in_memory().unwrap();
        let database = Database { connection };
        let endless =
            "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT max(x) FROM n";
        let count = || database.one(endless, [], |row| row.get::<_, i64>(0));
        // Neither the first query nor another one after it may run on.
        let error = database.within(PAUSE, |_| count().or_else(|_| count()));
        let error = explain(Path::new("a.db"), &error.unwrap_err());
        assert!(error.to_string().contains("far too long"), "{error}");
        let short = database.within(PAUSE, |database| {
            database.one("SELECT 5", [], |row| row.get::<_, i64>(0))
        });
        assert_eq!(short.unwrap(), Some(5));
    }

    #[test]
    fn a_store_needs_an_index() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE a(key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
                 CREATE TABLE b(key TEXT PRIMARY KEY, value BLOB);
                 CREATE TABLE c(key TEXT PRIMARY KEY, value BLOB) WITHOUT ROWID;
                 CREATE TABLE d(key TEXT, value BLOB);
                 CREATE TABLE e(key TEXT, value BLOB, UNIQUE (value, key));
                 CREATE TABLE f(key TEXT, value BLOB);
                 CREATE UNIQUE INDEX part ON f(key) WHERE value = 1;",
            )
            .unwrap();
        let database = Database { connection };
        let found = ["a", "b", "c", "d", "e", "f", "g"].map(|table| {
            let is_store = database.is_store(table, "key", "value");
            is_store.unwrap()
        });
        assert_eq!(found, [true, true, true, false, false, false, false]);
        assert!(!database.is_store("a", "key", "data").unwrap());
    }

    #[test]
    fn counts_follow_the_rows_of_each_chat() {
        let connection = Connection::open_in_memory().unwrap();
        let database = Database { connection };
        assert!(database.is_empty().unwrap());
        assert!(database.counts("t", "chat", &[]).unwrap().is_empty());
        let run = |sql: &str| database.connection.execute_batch(sql).unwrap();
        run("CREATE TABLE t(chat, changed); INSERT INTO t VALUES ('a', 5), ('b', 6), (NULL, 7);");
        assert!(!database.is_empty().unwrap());
        assert!(database.counts("t", "other", &[]).unwrap().is_empty());
        let counts = || {
            let more = [("max", "changed"), ("max", "not there")];
            database.counts("t", "chat", &more).unwrap()
        };
        let before = counts();
        assert_eq!(before.len(), 2);
        run("UPDATE t SET changed = 8 WHERE chat = 'a';");
        assert_ne!(counts()["a"], before["a"]);
        assert_eq!(counts()["b"], before["b"]);
        run("INSERT INTO t VALUES ('b', 1);");
        assert_ne!(counts()["b"], before["b"]);
        // No id is that long.
        run("INSERT INTO t VALUES (hex(zeroblob(1000)), 1);");
        assert_eq!(counts().len(), 2);
    }

    #[test]
    fn values_of_every_kind_can_be_read() {
        let connection = Connection::open_in_memory().unwrap();
        let sql =
            "SELECT 1777622400, 1777622400.5, '2026-05-01T08:00:00Z', x'FF41', NULL, '{\"a\":1}'";
        let database = Database { connection };
        database
            .one(sql, [], |row| {
                let time = Some("2026-05-01T08:00:00Z".to_string());
                assert_eq!(time_of(row, 0), time);
                assert_eq!(time_of(row, 1), time);
                assert_eq!(time_of(row, 2), time);
                assert_eq!(time_of(row, 4), None);
                assert_eq!(text(row, 0), None);
                assert_eq!(text(row, 3).as_deref(), Some("\u{fffd}A"));
                assert_eq!(json(row, 5), Some(serde_json::json!({"a": 1})));
                assert_eq!(json(row, 3), None);
                assert_eq!(number(row, 9), None);
                let stamp = stamp(row);
                assert!(stamp.starts_with("1777622400,1777622400.5,"), "{stamp}");
                assert_eq!(stamp.matches(',').count(), 6);
                Ok(())
            })
            .unwrap();
    }
}
