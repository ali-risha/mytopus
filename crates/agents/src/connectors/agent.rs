//! The table that describes an agent. Everything else in this folder works from these tables, so a
//! new agent needs one more table and hardly any code. See `docs/add-an-agent.md`.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::copies;
use super::draft::Draft;
use super::find::{self, Note};
use super::hooks::{self, Hook};
use super::instructions;
use super::permission::{self, Permission};
use super::project::{self, Project};
use super::skills::Skills;
use super::text::{self, Text};
use super::tools::{self, Tools};
use crate::{
    AgentError, Connector, Detected, Found, Limits, Machine, Plan, Record, Reworded, Wanted,
};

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
    /// Names in the settings folder that belong to another program. If there is nothing else in it,
    /// the agent is not installed.
    pub of_others: &'static [&'static str],
    /// How much text of ours is good for this agent.
    pub limits: Limits,
    /// The file with the person's own instructions for all chats.
    pub text: Option<Text>,
    /// Where tool connections are kept.
    pub tools: Option<Tools>,
    /// The start note: what the agent runs when a chat starts.
    pub hook: Option<Hook>,
    /// Where the agent keeps what it may use without asking, if it asks and Mytopus can add to it.
    pub permission: Option<Permission>,
    /// Where skills are kept.
    pub skills: Option<Skills>,
    /// More files with instructions, as patterns such as `rules/**/*.md`.
    pub rules: &'static [&'static str],
    /// Files that only this agent understands and that can move to another computer, as patterns.
    /// Never a file that runs by itself, that holds logins, or that one of the layers above edits.
    pub extras: &'static [&'static str],
    /// Those of the extras that are ready-made commands, also as patterns. Mytopus writes them as
    /// skills for other agents. The part of the name behind the last fixed folder is the name of
    /// the skill.
    pub commands: &'static [&'static str],
    /// Reads what the agent has remembered on its own.
    pub memories: fn(&Path, &Machine) -> Vec<Note>,
    /// What the agent reads in the folder of a project.
    pub project: Project,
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
        of_others: &[],
        limits: Limits { bytes: 0, lines: 0 },
        text: None,
        tools: None,
        hook: None,
        permission: None,
        skills: None,
        rules: &[],
        extras: &[],
        commands: &[],
        memories: |_, _| Vec::new(),
        project: Project::NOTHING,
        notes: &[],
    };

    /// All patterns of files that can move to another computer. A rule that only counts for some
    /// files is one of them.
    pub fn movable(&self) -> impl Iterator<Item = &'static str> {
        self.rules.iter().chain(self.extras).copied()
    }

    /// Whether only other programs use the settings folder.
    fn is_of_others(&self, folder: &Path) -> bool {
        let Ok(entries) = fs::read_dir(folder) else {
            return false;
        };
        let is_other = |name: &OsStr| self.of_others.iter().any(|other| name == *other);
        // One more than the names says enough, however many files there are.
        let entries = entries.flatten().take(self.of_others.len() + 1);
        let entries: Vec<bool> = entries.map(|entry| is_other(&entry.file_name())).collect();
        !entries.is_empty() && entries.into_iter().all(|is_other| is_other)
    }

    /// Connecting, refreshing and removing are the same work: compare what is there with what
    /// should be there. For a removal, that is nothing. `folder` is the agent's settings folder.
    pub fn compare(
        &'static self,
        machine: &Machine,
        folder: PathBuf,
        wanted: Option<&Wanted>,
        last: &Record,
    ) -> Result<Plan, AgentError> {
        let mut draft = Draft::new(self, machine, folder, last, wanted.is_none());
        // The Mytopus part can go into the same file, so this comes first.
        instructions::plan(&mut draft, wanted)?;
        text::plan(&mut draft, wanted.map_or("", |wanted| &wanted.text))?;
        tools::plan(&mut draft, wanted)?;
        hooks::plan(&mut draft, wanted.filter(|wanted| wanted.hooks))?;
        permission::plan(&mut draft, wanted)?;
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
        let is_there = folder.exists() && !self.is_of_others(&folder);
        let installed = is_there || (self.signs)(machine).iter().any(|sign| sign.exists());
        Detected {
            installed,
            folder: Some(folder),
            notes: self.notes.iter().map(|&note| note.to_owned()).collect(),
        }
    }

    fn can_be_unasked(&self, machine: &Machine) -> bool {
        let table = self.permission.as_ref();
        table.is_some_and(|table| (table.file)(machine, &(self.folder)(machine)).is_some())
    }

    fn plan(&self, machine: &Machine, wanted: &Wanted, last: &Record) -> Result<Plan, AgentError> {
        self.compare(machine, (self.folder)(machine), Some(wanted), last)
    }

    fn plan_removal(&self, machine: &Machine, last: &Record) -> Result<Plan, AgentError> {
        self.compare(machine, (self.folder)(machine), None, last)
    }

    fn find(&self, machine: &Machine, last: &Record) -> Result<Vec<Found>, AgentError> {
        Ok(find::find(self, machine, &(self.folder)(machine), last))
    }

    fn can_reword(&self, machine: &Machine, path: &Path, reworded: &Reworded) -> bool {
        let folder = (self.folder)(machine);
        instructions::new_content(self, machine, &folder, path, reworded).is_some()
    }

    fn find_in_project(&self, machine: &Machine, project: &Path) -> Vec<Found> {
        project::find(self, machine, project)
    }
}

#[cfg(test)]
mod tests {
    use super::super::apply;
    use super::super::edit::{Format, Node, Settings};
    use super::super::hooks::Runner;
    use super::super::tools::{Listing, Which};
    use super::*;
    use crate::{Change, Os, Tool, Transport};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    /// An agent that keeps its tools and the start note in the same file.
    const fn in_one_file(format: Format) -> Agent {
        Agent {
            id: "otter",
            name: "Otter",
            folder: |machine| machine.home.join(".otter"),
            tools: Some(Tools {
                files: |_, folder| vec![folder.join("settings")],
                which: Which::One,
                format,
                listing: Listing::Section("tools"),
                local: |tool| json!({"command": tool.command, "args": tool.args}),
                web: None,
                reserved: &[],
                longest_name: 40,
            }),
            hook: Some(Hook {
                file: "settings",
                format,
                list: &["events", "start"],
                grouped: false,
                version: None,
                runner: Runner::Program,
                entry: |start| json!({"command": start.program, "args": start.args}),
                output: |text| json!({"context": text}),
            }),
            ..Agent::EMPTY
        }
    }

    static AGENTS: [(Agent, &str); 3] = [
        (
            in_one_file(Format::Json),
            "{\n  \"tools\": { \"start note\": { \"command\": \"x\" } },\n  \"events\": { \"stop\": \
             [\"x\"] }\n}\n",
        ),
        (
            in_one_file(Format::Jsonc),
            "{\r\n\t\"tools\": {\"start note\": {\"command\": \"x\"},}, // mine\r\n\t\"events\": \
             {\"stop\": [\"x\"],},\r\n}",
        ),
        (
            in_one_file(Format::Yaml),
            "theme: dark # mine\nevents:\n    stop: [x]\n",
        ),
    ];

    #[test]
    fn tools_and_start_note_can_share_a_file() {
        let program = std::env::current_exe().unwrap().with_file_name("mytopus");
        let entry = |args: &[&str]| json!({"command": program, "args": args});
        let own = entry(&["mcp", "--agent", "otter"]);
        let start = json!([entry(&["hook", "otter", "session-start"])]);
        let weather = Tool {
            name: "weather".into(),
            transport: Transport::Stdio {
                command: "npx".into(),
                args: vec!["weather".into()],
                env: BTreeMap::new(),
            },
        };
        for (agent, text) in &AGENTS {
            for old in [Some(*text), None] {
                let place = tempfile::tempdir().unwrap();
                let machine = Machine {
                    os: if cfg!(windows) {
                        Os::Windows
                    } else {
                        Os::Linux
                    },
                    home: place.path().to_owned(),
                    vars: BTreeMap::new(),
                };
                let path = place.path().join(".otter").join("settings");
                if let Some(text) = old {
                    fs::create_dir(path.parent().unwrap()).unwrap();
                    fs::write(&path, text).unwrap();
                }
                // The person may have a tool that is called like the start note in our record.
                let mut tools = json!({"mytopus": own});
                if old.is_some_and(|text| text.contains("start note")) {
                    tools["start note"] = json!({"command": "x"});
                }
                let format = agent.tools.as_ref().unwrap().format;
                let step = |record: &mut Record, wanted: Option<&Wanted>| -> (Vec<Change>, Value) {
                    let plan = match wanted {
                        Some(wanted) => agent.plan(&machine, wanted, record),
                        None => agent.plan_removal(&machine, record),
                    };
                    let plan = plan.unwrap();
                    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
                    apply(&plan, &place.path().join("backups")).unwrap();
                    *record = plan.record;
                    let data = fs::read(&path).ok();
                    let settings = Settings::open(format, data.as_deref(), &[]).unwrap();
                    let now = settings.root().map(Node::value);
                    (plan.changes, now.unwrap_or_default())
                };
                let mut record = Record::default();
                let mut wanted = Wanted {
                    program: program.clone(),
                    text: String::new(),
                    skills: Vec::new(),
                    tools: Vec::new(),
                    hooks: true,
                    ..Wanted::default()
                };

                let (changes, now) = step(&mut record, Some(&wanted));
                assert_eq!(changes.len(), 1);
                assert_eq!(
                    changes[0].why,
                    "Adds the Mytopus tools to Otter. Shows your open tasks when a chat starts in \
                     Otter"
                );
                assert_eq!(changes[0].before.as_deref(), old.map(str::as_bytes));
                assert_eq!(now["tools"], tools);
                assert_eq!(now["events"]["start"], start);
                assert_eq!(record.tools, ["mytopus"]);
                assert!(step(&mut record, Some(&wanted)).0.is_empty());

                // Each of the two can change without the other one.
                wanted.hooks = false;
                let (changes, now) = step(&mut record, Some(&wanted));
                assert_eq!(changes[0].why, "Removes the start note from Otter");
                assert_eq!(now["tools"], tools);
                assert_eq!(now["events"].get("start"), None);
                wanted.hooks = true;
                step(&mut record, Some(&wanted));
                wanted.tools.push(weather.clone());
                let (changes, now) = step(&mut record, Some(&wanted));
                assert_eq!(changes[0].why, "Updates the tool connections in Otter");
                assert_eq!(now["tools"]["weather"]["command"], "npx");
                assert_eq!(now["events"]["start"], start);
                assert_eq!(record.tools, ["mytopus", "weather"]);

                let (changes, _) = step(&mut record, None);
                assert_eq!(
                    changes[0].why,
                    "Removes the Mytopus tools from Otter. Removes the start note from Otter"
                );
                assert_eq!(fs::read_to_string(&path).ok().as_deref(), old);
                assert_eq!(path.parent().unwrap().exists(), old.is_some());
                assert_eq!(record, Record::default());
            }
        }
    }
}
