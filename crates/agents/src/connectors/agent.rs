//! The table that describes an agent. Everything else in this folder works from these tables, so a
//! new agent needs one more table and hardly any code. See `docs/add-an-agent.md`.

use std::path::{Path, PathBuf};

use super::copies::{self, Skills};
use super::draft::Draft;
use super::find::{self, Note};
use super::hooks::{self, Hook};
use super::text::{self, Text};
use super::tools::{self, Tools};
use crate::{AgentError, Connector, Detected, Found, Limits, Machine, Plan, Record, Wanted};

/// Everything Mytopus knows about one agent.
pub(crate) struct Agent {
    /// Never changes, because connections are remembered under it.
    pub id: &'static str,
    /// The name people know.
    pub name: &'static str,
    /// The agent's own settings folder.
    pub folder: fn(&Machine) -> PathBuf,
    /// Other files or folders that show that the agent is installed.
    pub signs: fn(&Machine) -> Vec<PathBuf>,
    /// How much text of ours is good for this agent.
    pub limits: Limits,
    /// The file with the person's own instructions for all chats.
    pub text: Option<Text>,
    /// Where tool connections are kept.
    pub tools: Option<Tools>,
    /// The start note: what the agent runs when a chat starts.
    pub hook: Option<Hook>,
    /// Where skills are kept.
    pub skills: Option<Skills>,
    /// More files with instructions, as patterns such as `rules/**/*.md`.
    pub rules: &'static [&'static str],
    /// Files that only this agent understands and that can move to another computer, as patterns.
    /// Never a file that runs by itself, that holds logins, or that one of the layers above edits.
    pub extras: &'static [&'static str],
    /// Reads what the agent has remembered on its own.
    pub memories: fn(&Path, &Machine) -> Vec<Note>,
    /// Plain sentences for the person: what to do after connecting, and what this agent can't do.
    pub notes: &'static [&'static str],
}

impl Agent {
    /// An agent without anything, to start a table from.
    pub const EMPTY: Self = Self {
        id: "",
        name: "",
        folder: |machine| machine.home.clone(),
        signs: |_| Vec::new(),
        limits: Limits { bytes: 0, lines: 0 },
        text: None,
        tools: None,
        hook: None,
        skills: None,
        rules: &[],
        extras: &[],
        memories: |_, _| Vec::new(),
        notes: &[],
    };

    /// All patterns of files that can move to another computer. A rule that only counts for some
    /// files is one of them.
    pub fn movable(&self) -> impl Iterator<Item = &'static str> {
        self.rules.iter().chain(self.extras).copied()
    }

    /// Connecting, refreshing and removing are the same work: compare what is there with what
    /// should be there. For a removal, that is nothing.
    fn compare(
        &'static self,
        machine: &Machine,
        wanted: Option<&Wanted>,
        last: &Record,
    ) -> Result<Plan, AgentError> {
        let mut draft = Draft::new(self, machine, last, wanted.is_none());
        text::plan(&mut draft, wanted.map_or("", |wanted| &wanted.text))?;
        tools::plan(&mut draft, wanted)?;
        hooks::plan(&mut draft, wanted.filter(|wanted| wanted.hooks))?;
        copies::plan(&mut draft, wanted)?;
        draft.finish()
    }
}

impl Connector for &'static Agent {
    fn id(&self) -> &'static str {
        self.id
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn limits(&self) -> Limits {
        self.limits
    }

    fn detect(&self, machine: &Machine) -> Detected {
        let folder = (self.folder)(machine);
        let installed = folder.exists() || (self.signs)(machine).iter().any(|sign| sign.exists());
        Detected {
            installed,
            folder: Some(folder),
            notes: self.notes.iter().map(|&note| note.to_owned()).collect(),
        }
    }

    fn plan(&self, machine: &Machine, wanted: &Wanted, last: &Record) -> Result<Plan, AgentError> {
        self.compare(machine, Some(wanted), last)
    }

    fn plan_removal(&self, machine: &Machine, last: &Record) -> Result<Plan, AgentError> {
        self.compare(machine, None, last)
    }

    fn find(&self, machine: &Machine, last: &Record) -> Result<Vec<Found>, AgentError> {
        Ok(find::find(self, machine, last))
    }
}
