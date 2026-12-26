//! A made-up computer in a temporary folder, and short ways to look at chats.

use std::fs;
use std::path::{Path, PathBuf};

use mytopus_agents::{AgentError, ChatReader, ChatRef, Machine, Os};
use mytopus_core::chat::{Chat, Message, Role};
use proptest::strategy::Strategy;
use proptest::test_runner::{Config, TestRunner};
use rusqlite::Connection;
use tempfile::TempDir;

/// Paths of files, from the home folder on, and what is in them.
pub type Files = Vec<(String, Vec<u8>)>;

pub struct Home {
    folder: TempDir,
    pub machine: Machine,
}

impl Home {
    pub fn new() -> Self {
        Self::on(Os::Linux)
    }

    pub fn on(os: Os) -> Self {
        let folder = tempfile::tempdir().unwrap();
        // People have such names, and they must never be a problem.
        let home = folder.path().join("Ana María سارة");
        fs::create_dir(&home).unwrap();
        let vars = Default::default();
        Self {
            folder,
            machine: Machine { os, home, vars },
        }
    }

    /// Sets a variable to a folder outside the home folder.
    pub fn moved(&mut self, variable: &str, folder: &str) -> PathBuf {
        let path = self.outside(folder);
        fs::create_dir_all(&path).unwrap();
        let value = path.to_str().unwrap().to_string();
        self.machine.vars.insert(variable.to_string(), value);
        path
    }

    /// A path outside the home folder.
    pub fn outside(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn path(&self, path: &str) -> PathBuf {
        self.machine.home.join(path)
    }

    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// Makes a database the way agents do. As long as the connection is open, the agent is
    /// running, and what it wrote is still in the log beside the database.
    pub fn database(&self, path: impl AsRef<Path>, sql: &str) -> Connection {
        let path = self.machine.home.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch("PRAGMA journal_mode = wal; PRAGMA synchronous = off;")
            .unwrap();
        connection.execute_batch(sql).unwrap();
        connection
    }

    /// Makes it look as if the agent is in the middle of a change to one of its databases. The
    /// change ends when the returned file is removed.
    pub fn start_change(&self, database: &str) -> PathBuf {
        let journal = [0xD9, 0xD5, 0x05, 0xF9, 0x20, 0xA1, 0x63, 0xD7];
        self.write(&format!("{database}-journal"), journal)
    }

    /// Everything in the home folder.
    pub fn files(&self) -> Files {
        let mut files = Files::new();
        let mut folders = vec![self.machine.home.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let name = path.strip_prefix(&self.machine.home).unwrap();
                    let name = name.to_str().unwrap().replace('\\', "/");
                    files.push((name, fs::read(path).unwrap()));
                }
            }
        }
        files.sort();
        files
    }

    /// The only chat in the home folder, read.
    pub fn read_one(&self, agent: &str) -> Chat {
        let chats = self.list(agent);
        assert_eq!(chats.len(), 1, "{chats:?}");
        self.read(agent, &chats[0]).unwrap()
    }

    pub fn list(&self, agent: &str) -> Vec<ChatRef> {
        reader(agent).list(&self.machine).unwrap()
    }

    pub fn read(&self, agent: &str, chat: &ChatRef) -> Result<Chat, AgentError> {
        reader(agent).read(&self.machine, chat)
    }

    /// The ids of all chats, in order.
    pub fn sessions(&self, agent: &str) -> Vec<String> {
        let mut sessions: Vec<String> = self
            .list(agent)
            .into_iter()
            .map(|chat| chat.session)
            .collect();
        sessions.sort();
        sessions
    }
}

/// Runs a test with many random values. If it fails, the smallest value is shown for which it does.
pub fn check<S: Strategy>(cases: u32, values: S, test: impl Fn(S::Value)) {
    let config = Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    };
    let result = TestRunner::new(config).run(&values, |value| {
        test(value);
        Ok(())
    });
    if let Err(error) = result {
        panic!("{error}");
    }
}

/// Makes a file look as if it was changed last a minute ago.
pub fn make_older(path: &Path) {
    let file = fs::File::options().write(true).open(path).unwrap();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    file.set_modified(past).unwrap();
}

/// Makes a link to a folder. Windows only allows that to some accounts, so a junction is used
/// there, which every account may create.
pub fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        let command = command.args(["/C", "mklink", "/J"]).arg(link).arg(target);
        assert!(command.output().unwrap().status.success());
    }
}

pub fn reader(agent: &str) -> Box<dyn ChatReader> {
    mytopus_agents::chats::by_agent(agent).unwrap()
}

/// A made-up chat file from the folder with samples.
pub fn sample(agent: &str, name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/chats");
    fs::read_to_string(folder.join(agent).join(name)).unwrap()
}

/// Every message as `who: text`.
pub fn said(chat: &Chat) -> Vec<String> {
    let line = |message: &Message| match message.role {
        Role::User => format!("user: {}", message.text),
        Role::Assistant => format!("assistant: {}", message.text),
        Role::Tool => {
            let tool = message.tool.as_deref().unwrap_or("?");
            format!("{tool}: {}", message.text)
        }
    };
    chat.messages.iter().map(line).collect()
}

/// Title, folder, first and last time.
pub fn facts(chat: &Chat) -> [&str; 4] {
    [&chat.title, &chat.folder, &chat.started, &chat.ended]
        .map(|fact| fact.as_deref().unwrap_or("-"))
}

/// Samples mark everything that must never be read with a word in capital letters.
pub fn assert_nothing_hidden(chat: &Chat) {
    assert_no_marks(chat, &["UNDONE"]);
    // What the person did not take back yet is a normal part of the chat.
    assert_nothing_hidden_yet(chat);
}

/// The same for a chat of which the end is missing.
pub fn assert_nothing_hidden_yet(chat: &Chat) {
    let marks = [
        "HIDDEN", "INJECTED", "SUBAGENT", "PROGRAM", "BRAIN", "SECRET",
    ];
    assert_no_marks(chat, &marks);
}

fn assert_no_marks(chat: &Chat, marks: &[&str]) {
    let text = format!("{chat:?}");
    for mark in marks {
        assert!(!text.contains(mark), "{mark} in {text}");
    }
}
