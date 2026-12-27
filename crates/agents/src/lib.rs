//! One connector per agent: finding what an agent already has, giving it what the brain knows,
//! and removing all of that again. The rules are in `docs/design.md`, "Rules for connectors".

pub mod chats;
pub mod connectors;
pub mod machine;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mytopus_core::chat::Chat;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use machine::{Machine, Os};

/// Why a connector stopped. The text is shown to the person, so it is in plain words, and it
/// never contains file contents.
#[derive(Debug, Error)]
pub enum AgentError {
    /// The file is not in the format we know. Nothing was changed.
    #[error("{path} is not in a format Mytopus knows: {why}. Nothing was changed.")]
    Unknown { path: PathBuf, why: String },
    /// The file changed between planning and writing. Nothing was changed.
    #[error("{0} was changed by another program in the meantime. Nothing was changed.")]
    Changed(PathBuf),
    /// A link points out of the agent's folder.
    #[error(
        "{0} is a link to another place. Mytopus does not follow links out of the folder of an agent."
    )]
    Link(PathBuf),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// A skill folder: relative paths with forward slashes, one of them `SKILL.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// A setting of a tool connection. Secrets are only ever named, never held here. As JSON, it is
/// the text itself, or `{"secret": "label"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WrittenSetting", into = "WrittenSetting")]
pub enum Setting {
    Plain(String),
    /// Label of a secret that each computer keeps in its own keychain.
    Secret(String),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WrittenSetting {
    Plain(String),
    Secret { secret: String },
}

impl From<WrittenSetting> for Setting {
    fn from(setting: WrittenSetting) -> Self {
        match setting {
            WrittenSetting::Plain(text) => Self::Plain(text),
            WrittenSetting::Secret { secret } => Self::Secret(secret),
        }
    }
}

impl From<Setting> for WrittenSetting {
    fn from(setting: Setting) -> Self {
        match setting {
            Setting::Plain(text) => Self::Plain(text),
            Setting::Secret(secret) => Self::Secret { secret },
        }
    }
}

/// How to reach a tool (an MCP server).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Transport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, Setting>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, Setting>,
    },
}

/// One tool connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    #[serde(flatten)]
    pub transport: Transport,
}

/// What an agent should have after connecting or refreshing.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    /// Full path of the `mytopus` program, for the MCP server and the hooks.
    pub program: PathBuf,
    /// Markdown for the block between the markers. Already cut to [`Limits`]. Empty means no block.
    pub text: String,
    pub skills: Vec<Skill>,
    /// Tool connections other than Mytopus itself. A tool that needs a secret is written as
    /// `<program> run-tool --agent <agent> <name>`, so no secret ever lands in an agent's file.
    pub tools: Vec<Tool>,
    /// Add the start-of-chat hook where the agent has one.
    pub hooks: bool,
    /// Let the agent use the tools of Mytopus itself without asking the person each time. Has no
    /// effect unless [`Connector::can_be_unasked`] says yes.
    pub unasked: bool,
    /// Customizations that only this agent understands, by path relative to its settings folder,
    /// as in [`FoundItem::File`].
    pub files: BTreeMap<String, Vec<u8>>,
    /// Files of the person whose content the brain has as an earlier version of the same skill or
    /// customization: the full path, and the SHA-256 of that content as in [`Record::files`]. As
    /// long as they say exactly that, they can be brought up to date without losing anything.
    pub settled: BTreeMap<PathBuf, String>,
    /// Files with the person's own instructions that say what the brain has as an earlier version.
    /// Only those for which [`Connector::can_reword`] said yes.
    pub instructions: BTreeMap<PathBuf, Reworded>,
}

/// An earlier text, and the one that the person wants now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reworded {
    pub before: String,
    pub after: String,
}

/// How much text an agent can take in its personal instruction file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub bytes: usize,
    pub lines: usize,
}

/// Whether an agent is on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Detected {
    pub installed: bool,
    /// The agent's own settings folder.
    pub folder: Option<PathBuf>,
    /// Plain sentences the person should know, for example that a hook must be trusted once.
    pub notes: Vec<String>,
}

/// One file that will be created, changed or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    /// Content now. `None` if the file does not exist.
    pub before: Option<Vec<u8>>,
    /// Content afterwards. `None` removes the file.
    pub after: Option<Vec<u8>>,
    /// Plain sentence, such as "Adds the Mytopus tools to Codex".
    pub why: String,
}

/// What Mytopus wrote for one agent on this computer. Kept in `connections/<agent>.json`, so that
/// a refresh and a removal know exactly what is ours.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Files that belong to Mytopus completely (copies of skills and customizations), with the
    /// SHA-256 we wrote.
    #[serde(default)]
    pub files: BTreeMap<PathBuf, String>,
    /// Names of the tool connections we added.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Folders we created and may remove again when they are empty.
    #[serde(default)]
    pub folders: Vec<PathBuf>,
    /// What we created besides our own entries, for each file: `file` for the file itself,
    /// `/mcpServers` for a section in it. It goes away with our last entry if nothing else is in
    /// it, so that a removal gives back exactly the file from before.
    #[serde(default)]
    pub created: BTreeMap<PathBuf, Vec<String>>,
    /// Our entries in each settings file (tool connections, the hook and the permission) exactly as
    /// we wrote them, to notice if the person changed one. They never hold a secret.
    #[serde(default)]
    pub entries: BTreeMap<PathBuf, BTreeMap<String, serde_json::Value>>,
}

/// Everything a connect, refresh or removal will do.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// The record to save once the changes are written.
    pub record: Record,
    /// Plain sentences for the person, for example a skill that was left alone because a
    /// different one with the same name exists.
    pub notes: Vec<String>,
    /// The agent's own folders and files. Nothing outside of them is ever written.
    pub places: Vec<PathBuf>,
    /// Changed files that hold nothing but what Mytopus wrote, so they need no backup.
    pub own: Vec<PathBuf>,
    /// Folders that Mytopus created and that go away after the changes if they are empty.
    pub cleanup: Vec<PathBuf>,
}

/// Something an agent already has that could go into the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub origin: PathBuf,
    pub from: Source,
    pub what: FoundItem,
}

/// Whose something is that an agent has. The person decides about each of them separately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The person or the agent itself made it, for all work.
    Own,
    /// It came with the person's account at the maker of the agent, for example from their
    /// company.
    Account,
    /// It belongs to a plugin with this name.
    Plugin(String),
    /// A ready-made command, written as a skill so that other agents understand it.
    Command,
    /// It lies in this folder of a project and only counts for work there.
    Project(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoundItem {
    /// One entry of the agent's own memory.
    Fact {
        title: String,
        text: String,
    },
    /// The person's own instructions, without the Mytopus block.
    Instructions {
        text: String,
    },
    Skill(Skill),
    /// Secrets are already replaced by [`Setting::Secret`].
    Tool(Tool),
    /// A customization only this agent understands: subagents, commands, themes, key bindings.
    /// `name` is relative to the agent's settings folder.
    File {
        name: String,
        data: Vec<u8>,
    },
}

/// One agent.
pub trait Connector: Send + Sync {
    /// Stable id, such as `claude-code`.
    fn id(&self) -> &'static str;
    /// Name for people, such as `Claude Code`.
    fn name(&self) -> &'static str;
    fn limits(&self) -> Limits;
    fn detect(&self, machine: &Machine) -> Detected;
    /// Whether [`Wanted::unasked`] has an effect: the agent asks before it uses a tool, and it keeps
    /// in a file what it need not ask about.
    fn can_be_unasked(&self, _machine: &Machine) -> bool {
        false
    }
    /// Work out the changes for connecting or refreshing. Reads only. An empty list of changes
    /// means everything is already as wanted.
    fn plan(&self, machine: &Machine, wanted: &Wanted, last: &Record) -> Result<Plan, AgentError>;
    /// Work out how to remove everything Mytopus added. Reads only.
    fn plan_removal(&self, machine: &Machine, last: &Record) -> Result<Plan, AgentError>;
    /// What the agent already has. Leaves out everything Mytopus wrote itself.
    fn find(&self, machine: &Machine, last: &Record) -> Result<Vec<Found>, AgentError>;
    /// Whether a file with instructions from [`Connector::find`] says just the earlier text, and can
    /// get the newer one without losing anything.
    fn can_reword(&self, _machine: &Machine, _path: &Path, _reworded: &Reworded) -> bool {
        false
    }
    /// What lies for this agent in the folder of a project: instructions, rules, skills and
    /// commands. Everything in it comes from [`Source::Project`].
    fn find_in_project(&self, _machine: &Machine, _project: &Path) -> Vec<Found> {
        Vec::new()
    }
}

/// Points to one chat without reading it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRef {
    /// The agent's own id for this chat.
    pub session: String,
    /// The chat's file, or the database it is in.
    pub path: PathBuf,
    /// Changes whenever the chat changed, for example time and size.
    pub stamp: String,
}

/// Reads one agent's chats.
pub trait ChatReader: Send + Sync {
    fn agent(&self) -> &'static str;
    /// All chats, without reading their messages where possible. No chats is not an error.
    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError>;
    /// Read one chat. Unknown kinds of lines are skipped. If nothing in the file is familiar,
    /// fail with [`AgentError::Unknown`].
    fn read(&self, machine: &Machine, chat: &ChatRef) -> Result<Chat, AgentError>;
}
