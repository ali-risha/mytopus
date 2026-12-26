//! A made-up computer in a temporary folder, and short ways to look at chats.

use std::fs;
use std::path::{Path, PathBuf};

use mytopus_agents::{AgentError, ChatReader, ChatRef, Machine, Os};
use mytopus_core::chat::{Chat, Role};
use rusqlite::Connection;
use tempfile::TempDir;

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
        let path = self.folder.path().join(folder);
        fs::create_dir_all(&path).unwrap();
        let value = path.to_str().unwrap().to_string();
        self.machine.vars.insert(variable.to_string(), value);
        path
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
            .execute_batch("PRAGMA journal_mode = wal;")
            .unwrap();
        connection.execute_batch(sql).unwrap();
        connection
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
    let line = |message: &mytopus_core::chat::Message| match message.role {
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
    let text = format!("{chat:?}");
    for mark in [
        "HIDDEN", "INJECTED", "SUBAGENT", "PROGRAM", "BRAIN", "SECRET", "UNDONE",
    ] {
        assert!(!text.contains(mark), "{mark} in {text}");
    }
}
