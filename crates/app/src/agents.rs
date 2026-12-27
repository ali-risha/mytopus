//! Connecting agents: writing what they should know into their files, keeping that up to date,
//! taking it away again, and bringing in what they already know.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mytopus_agents::connectors::secrets::{self, Ready};
use mytopus_agents::connectors::{apply, custom, needs_its_plugin};
use mytopus_agents::{Connector, Found, FoundItem, Plan, Record, Source, Tool, Transport, Wanted};
use mytopus_core::body::Body;
use mytopus_core::chats::Chats;
use mytopus_core::files;
use mytopus_core::folder;
use mytopus_core::guard::clean;
use mytopus_core::ids::hex;
use mytopus_core::items::{BrainError, Draft, View, Who};
use mytopus_core::keychain::{self, Keychain};
use mytopus_core::names::slug;
use mytopus_core::op::Kind;
use mytopus_core::screen::redact;
use mytopus_core::store::{Lock, Store, lock, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::areas::keeps_chats;
use crate::brief::{
    Brief, FACTS_HEADING, SKILL_FILE, SOURCE, SOURCE_AGENT, SOURCE_NAME, brief, settled, tools_for,
};
use crate::config::{Config, Custom, Mode, Options, Status, real_path};
use crate::error::{Answer, ApiError, Code};
use crate::items::{StillSeen, plain_words};
use crate::program;
use crate::show::{FileDiff, ShownSource, data_lines, kind_name, preview};
use crate::sync::{Decided, Earlier, Taken, area_of_memory};
use crate::{Brain, Inner};

/// Settings files of agents can be large, because some agents also keep their history in them.
const MAX_AGENT_FILE: usize = 40 << 20;
const MAX_NAME: usize = 60;
/// An agent is noted as used at most this often.
const NOTE_USE_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Serialize)]
pub(crate) struct Agents {
    agents: Vec<Agent>,
}

#[derive(Debug, Serialize)]
struct Agent {
    id: String,
    name: String,
    installed: bool,
    connected: bool,
    options: Option<Options>,
    /// Whether the option `unasked` has an effect.
    can_be_unasked: bool,
    last_used: Option<i64>,
    /// The person has decided about what it already knows. Only then new things come in from it.
    reviewed: bool,
    /// The folder of an agent that the person described.
    folder: Option<String>,
    outdated: bool,
    notes: Vec<String>,
    problem: Option<ApiError>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PreviewRequest {
    id: String,
    #[serde(default)]
    options: Option<Options>,
    #[serde(default)]
    remove: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct Preview {
    changes: Vec<ShownChange>,
    notes: Vec<String>,
    stamp: String,
}

#[derive(Debug, Serialize)]
struct ShownChange {
    path: String,
    why: String,
    what: &'static str,
    diff: Vec<FileDiff>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectRequest {
    id: String,
    options: Options,
    stamp: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DisconnectRequest {
    id: String,
    stamp: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Notes {
    notes: Vec<String>,
}

/// What did not work, by the name of the agent.
#[derive(Debug, Serialize)]
pub(crate) struct Problems {
    problems: Vec<AgentProblem>,
}

#[derive(Debug, Serialize)]
struct AgentProblem {
    agent: String,
    problem: ApiError,
}

#[derive(Debug, Serialize)]
pub(crate) struct Knows {
    found: Vec<ShownThing>,
}

#[derive(Debug, Serialize)]
struct ShownThing {
    key: String,
    kind: &'static str,
    title: String,
    preview: String,
    path: String,
    source: Option<ShownSource>,
    /// It can only go to this area.
    area: Option<String>,
    /// The person did not want it, or they deleted what became of it.
    left: bool,
    known: bool,
    /// What looks odd in it. It waits for the person's OK then, also after it was brought in.
    reasons: Vec<String>,
    /// Files besides the text, for a skill.
    files: Vec<String>,
    problem: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BringInRequest {
    id: String,
    area: String,
    keys: BTreeSet<String>,
    /// What the person has seen and did not want. It never comes in by itself.
    #[serde(default)]
    left: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct BroughtIn {
    saved: usize,
    /// How many of them wait for the person's OK, because something looks odd.
    waiting: usize,
    skipped: Vec<Skipped>,
}

#[derive(Debug, Serialize)]
struct Skipped {
    title: String,
    why: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OtherRequest {
    name: String,
    #[serde(default)]
    folder: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Other {
    id: String,
    text: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Secrets {
    secrets: Vec<ShownSecret>,
}

#[derive(Debug, Serialize)]
struct ShownSecret {
    name: String,
    tools: Vec<String>,
    saved: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetSecret {
    name: String,
    value: Zeroizing<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NamedSecret {
    name: String,
}

/// What Mytopus wrote for one agent on this computer: `connections/<agent>.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Connection {
    pub record: Record,
    /// Stands for what the agent should have had when its files were last written.
    wanted: String,
    /// Only there while files are being written. If it is still there later, the computer went
    /// off in between.
    #[serde(skip_serializing_if = "Option::is_none")]
    doing: Option<Doing>,
}

/// What was about to be written.
#[derive(Debug, Serialize, Deserialize)]
struct Doing {
    record: Record,
    /// The SHA-256 of each file as it should become. `None` if it goes away.
    files: BTreeMap<PathBuf, Option<String>>,
}

impl Connection {
    /// If the last writing was not finished, find out how far it came. Otherwise files that
    /// Mytopus did write would count as the person's own.
    fn after_a_break(mut self) -> Self {
        fn settle<T>(
            old: &mut BTreeMap<PathBuf, T>,
            new: BTreeMap<PathBuf, T>,
            is_new: &dyn Fn(&PathBuf) -> bool,
        ) {
            old.retain(|path, _| !is_new(path));
            old.extend(new.into_iter().filter(|(path, _)| is_new(path)));
        }
        let Some(Doing { record: new, files }) = self.doing.take() else {
            return self;
        };
        let is_new = |path: &PathBuf| {
            let hash = |data: Vec<u8>| hex(&Sha256::digest(&data));
            files.get(path).is_none_or(|after| {
                files::read(path, MAX_AGENT_FILE as u64).is_ok_and(|now| now.map(hash) == *after)
            })
        };
        settle(&mut self.record.files, new.files, &is_new);
        settle(&mut self.record.created, new.created, &is_new);
        settle(&mut self.record.entries, new.entries, &is_new);
        for tool in new.tools {
            if !self.record.tools.contains(&tool) {
                self.record.tools.push(tool);
            }
        }
        for folder in new.folders {
            if !self.record.folders.contains(&folder) {
                self.record.folders.push(folder);
            }
        }
        // Look at everything again.
        self.wanted.clear();
        self
    }
}

/// What the person copies into the settings of an agent that Mytopus does not know.
fn text_for(program: &Path, id: &str) -> String {
    let entry = serde_json::json!({
        "mcpServers": {
            "mytopus": {
                "command": program.display().to_string(),
                "args": ["mcp", "--agent", id],
            }
        }
    });
    serde_json::to_string_pretty(&entry).expect("this is valid JSON")
}

fn hash(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// A short text that stands for some contents. It changes when any of them does.
struct Mark(Sha256);

impl Mark {
    fn new() -> Self {
        Self(Sha256::new())
    }

    fn part(&mut self, data: impl AsRef<[u8]>) {
        let data = data.as_ref();
        self.0.update((data.len() as u64).to_le_bytes());
        self.0.update(data);
    }

    fn files<'a>(&mut self, files: impl IntoIterator<Item = (&'a String, &'a Vec<u8>)>) {
        for (path, data) in files {
            self.part("file");
            self.part(path);
            self.part(data);
        }
    }

    fn finish(self) -> String {
        hex(&self.0.finalize()[..16])
    }

    fn of_wanted(wanted: &Wanted) -> String {
        let mut mark = Self::new();
        mark.part(wanted.program.as_os_str().as_encoded_bytes());
        mark.part(&wanted.text);
        mark.part([u8::from(wanted.hooks)]);
        if wanted.unasked {
            mark.part("unasked");
        }
        for skill in &wanted.skills {
            mark.part("skill");
            mark.part(&skill.name);
            mark.files(&skill.files);
        }
        for tool in &wanted.tools {
            mark.part("tool");
            mark.part(serde_json::to_vec(tool).expect("a tool is valid JSON"));
        }
        mark.part("extras");
        mark.files(&wanted.files);
        for (path, text) in &wanted.instructions {
            mark.part("instructions");
            mark.part(path.as_os_str().as_encoded_bytes());
            mark.part(&text.before);
            mark.part(&text.after);
        }
        mark.finish()
    }

    fn of_plan(plan: &Plan) -> String {
        let mut mark = Self::new();
        for change in &plan.changes {
            mark.part(change.path.as_os_str().as_encoded_bytes());
            for data in [&change.before, &change.after] {
                match data {
                    Some(data) => {
                        mark.part("+");
                        mark.part(data);
                    }
                    None => mark.part("-"),
                }
            }
        }
        mark.finish()
    }
}

/// Something that an agent already knows, in the form that the brain keeps.
#[derive(Clone)]
pub(crate) struct Thing {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub path: PathBuf,
    pub from: Source,
    /// The only area that it can go to.
    pub area: Option<String>,
    /// It is the only thing of its kind in its file.
    pub is_alone: bool,
    /// Something else in the same file has the same title.
    pub is_double: bool,
    /// SHA-256 of its main file as it is on the disk, if it belongs to the person.
    main: Option<String>,
    /// Why it can't be used anywhere else.
    pub problem: Option<&'static str>,
}

/// An agent that Mytopus knows, or one that the person described.
pub(crate) enum AnyAgent<'a> {
    Known(&'a dyn Connector),
    Custom(Box<dyn Connector>),
}

impl<'a> std::ops::Deref for AnyAgent<'a> {
    type Target = dyn Connector + 'a;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Known(agent) => *agent,
            Self::Custom(agent) => &**agent,
        }
    }
}

/// What an agent knows without asking, as plain words.
#[derive(Debug, Default)]
pub(crate) struct AlreadyReads {
    /// Only rules and what the person wrote for this agent. A fact that quotes a rule does not
    /// stand for the rule.
    pub rules: String,
    /// All of it.
    pub facts: String,
}

impl Thing {
    fn new(found: Found, agent_name: &str) -> Self {
        let mut files = BTreeMap::new();
        let mut problem = None;
        let mut main = None;
        let is_own = found.from == Source::Own;
        let (kind, title, text) = match found.what {
            FoundItem::Fact { title, text } => (Kind::Fact, title, text),
            FoundItem::Instructions { text } => {
                let title = match &found.from {
                    Source::Project(folder) => {
                        let name = |path: &Path| {
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        };
                        format!("{} of {}", name(&found.origin), name(folder))
                    }
                    _ => format!("Instructions from {agent_name}"),
                };
                (Kind::Instruction, title, text)
            }
            FoundItem::Skill(mut skill) => {
                if matches!(found.from, Source::Plugin(_) | Source::Account)
                    && needs_its_plugin(&skill)
                {
                    problem = Some("It needs other files of its plugin, so it only works there.");
                }
                let text = skill.files.remove(SKILL_FILE).unwrap_or_default();
                if std::str::from_utf8(&text).is_err() {
                    // Nobody could write it again as it was.
                    problem = Some(
                        "Its SKILL.md is not saved as UTF-8, so Mytopus can't read all letters.",
                    );
                }
                main = is_own.then(|| hash(&text));
                files = skill.files;
                let text = String::from_utf8_lossy(&text).into_owned();
                (Kind::Skill, skill.name, text)
            }
            FoundItem::Tool(tool) => {
                let text = serde_json::to_string_pretty(&tool).expect("a tool is valid JSON");
                (Kind::Tool, tool.name, text)
            }
            FoundItem::File { name, data } => {
                main = is_own.then(|| hash(&data));
                let text = String::from_utf8(data).unwrap_or_else(|e| {
                    files.insert("content".into(), e.into_bytes());
                    String::new()
                });
                (Kind::AgentFile, name, text)
            }
        };
        Self {
            kind,
            title,
            // The brain keeps it this way, so it is recognized later. For example, files on
            // Windows have other line endings.
            text: clean(&text),
            files,
            path: found.origin,
            from: found.from,
            area: None,
            is_alone: true,
            is_double: false,
            main,
            problem,
        }
    }

    /// The files that it consists of, with their SHA-256, if it belongs to the person.
    pub fn on_disk(&self) -> BTreeMap<PathBuf, String> {
        let mut files = BTreeMap::new();
        let Some(main) = &self.main else {
            return files;
        };
        if self.kind == Kind::Skill {
            files.insert(self.path.join(SKILL_FILE), main.clone());
            for (name, data) in &self.files {
                let path = name
                    .split('/')
                    .fold(self.path.clone(), |path, part| path.join(part));
                files.insert(path, hash(data));
            }
        } else {
            files.insert(self.path.clone(), main.clone());
        }
        files
    }

    /// Two things with the same sense say the same.
    pub fn sense(
        kind: Kind,
        agent: &str,
        title: &str,
        text: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> String {
        let mut mark = Mark::new();
        mark.part(kind_name(kind));
        match kind {
            Kind::Fact | Kind::Instruction => mark.part(plain_words(text)),
            Kind::Tool => {
                // The same connection can be written in different ways.
                let tool = serde_json::from_str::<Tool>(text).ok();
                let transport = tool.and_then(|t| serde_json::to_vec(&t.transport).ok());
                mark.part(title.to_lowercase());
                mark.part(transport.unwrap_or_default());
            }
            _ => {
                if kind == Kind::AgentFile {
                    mark.part(agent);
                }
                mark.part(title.to_lowercase());
                mark.part(text.trim_end());
                mark.files(files);
            }
        }
        mark.finish()
    }

    pub fn own_sense(&self, agent: &str) -> String {
        Self::sense(self.kind, agent, &self.title, &self.text, &self.files)
    }

    /// Stands for this thing until it changes.
    fn key(&self) -> String {
        let mut mark = Mark::new();
        mark.part(kind_name(self.kind));
        mark.part(self.path.as_os_str().as_encoded_bytes());
        mark.part(&self.title);
        mark.part(&self.text);
        mark.files(&self.files);
        mark.finish()
    }

    pub fn draft(self, agent: &str, area: &str) -> Draft {
        let area = self.area.as_deref().unwrap_or(area);
        let mut draft = Draft::new(self.kind, area, &self.title, &self.text);
        draft.all_files = true;
        if let Some(source) = ShownSource::of(&self.from) {
            let fields = [
                (SOURCE, Some(source.kind.to_owned())),
                (SOURCE_NAME, source.name),
                (SOURCE_AGENT, Some(agent.to_owned())),
            ];
            let fields = fields.into_iter().filter(|(_, value)| value.is_some());
            draft
                .fields
                .extend(fields.map(|(name, value)| (name.into(), value)));
        }
        draft.files = self
            .files
            .into_iter()
            .map(|(path, data)| (path, Some(data)))
            .collect();
        if self.kind == Kind::AgentFile {
            draft.fields.insert("agent".into(), Some(agent.into()));
        }
        draft
    }
}

/// The sense of one version of something in the brain.
pub(crate) fn sense_of(store: &Store, kind: Kind, body: &Body) -> String {
    let mut files = BTreeMap::new();
    if matches!(kind, Kind::Skill | Kind::AgentFile) {
        for (path, file) in &body.files {
            files.insert(path.clone(), store.file(file).unwrap_or_default());
        }
    }
    let agent = body.field("agent").unwrap_or_default();
    Thing::sense(kind, agent, &body.name, &body.text, &files)
}

/// Senses of everything of the kinds that agents can bring in.
fn known_senses(brain: &Brain) -> BTreeSet<String> {
    let views = brain.store.views(&Who::Person).into_iter();
    views
        .map(|view| sense_of(brain.store, view.kind, &view.body))
        .collect()
}

fn tool_in(view: &View) -> Option<Tool> {
    let is_tool = view.kind == Kind::Tool;
    let mut tool: Tool = serde_json::from_str(is_tool.then_some(&view.body.text)?).ok()?;
    tool.name.clone_from(&view.body.name);
    Some(tool)
}

/// The logins that something needs. Only tool connections need any.
pub(crate) fn tool_logins(view: &View) -> BTreeSet<String> {
    let tool = tool_in(view);
    tool.map(|tool| secrets::labels(&tool)).unwrap_or_default()
}

/// What gets the logins of a tool connection: an address, or a program with everything that decides
/// what it does. The name is not a part of it, because a login stays when only the name changes.
fn receiver(tool: &Tool) -> String {
    let receiver = match secrets::rename(tool, "").transport {
        // More headers for the same address change nothing.
        Transport::Http { url, .. } => json!(url),
        program => json!(program),
    };
    hex(&Sha256::digest(receiver.to_string())[..16])
}

/// Agents that the person has not connected get nothing.
pub(crate) fn check_connected(config: &Config, agent: &str) -> Answer<()> {
    if config.agents.contains_key(agent) || config.other_agents.contains_key(agent) {
        return Ok(());
    }
    let message = "This agent is not connected to Mytopus.";
    Err(ApiError::new(Code::NotAllowed, message)
        .hint("The person can connect it in the Mytopus app."))
}

/// The name of a login in the keychain. Keychains have different ideas of what a name may be.
fn keychain_name(label: &str) -> String {
    format!("tool-{}", hex(&Sha256::digest(label.as_bytes())[..16]))
}

/// A login that tool connections in the brain need.
#[derive(Default)]
struct Needed {
    /// The names of these tools.
    tools: Vec<String>,
    /// There are only several if different tools have the same name, for example in two areas.
    receivers: BTreeSet<String>,
}

/// Logins are saved together with their [`receiver`], and nothing else ever gets them.
fn saved_login(
    keychain: &dyn Keychain,
    label: &str,
    receiver: &str,
) -> Answer<Option<Zeroizing<String>>> {
    let saved = keychain.get(&keychain_name(label))?;
    let saved = saved.as_ref().and_then(|saved| saved.split_once(' '));
    let login = saved.filter(|(saved_for, _)| *saved_for == receiver);
    Ok(login.map(|(_, login)| Zeroizing::new(login.to_owned())))
}

impl Inner {
    /// All agents that Mytopus can read: those that it knows, and those with a folder that the
    /// person chose.
    pub(crate) fn agents_in(&self, config: &Config) -> Vec<AnyAgent<'_>> {
        let known = self.known.connectors.iter().map(|c| AnyAgent::Known(&**c));
        let customs = config
            .custom_agents
            .iter()
            .map(|(id, own)| AnyAgent::Custom(custom(id, &own.name, own.folder.clone())));
        known.chain(customs).collect()
    }

    fn connection_file(&self, agent: &str) -> PathBuf {
        let folder = self.places.home.join("connections");
        folder.join(format!("{agent}.json"))
    }

    pub(crate) fn connection(&self, agent: &str) -> Answer<Connection> {
        let path = self.connection_file(agent);
        let data = files::read(&path, 64 << 20).map_err(|e| ApiError::file(&path, &e))?;
        // Without a record, everything counts as the person's own, so nothing gets lost.
        let connection: Option<Connection> =
            data.and_then(|data| serde_json::from_slice(&data).ok());
        Ok(connection.unwrap_or_default().after_a_break())
    }

    fn save_connection(&self, agent: &str, connection: &Connection) -> Answer<()> {
        let path = self.connection_file(agent);
        let text = serde_json::to_vec_pretty(connection).expect("a record is valid JSON");
        files::replace(&path, &text).map_err(|e| ApiError::file(&path, &e))
    }

    /// Only one program at a time may plan and write.
    fn hold_connections(&self) -> Answer<Lock> {
        let path = self.places.home.join("connections.lock");
        Ok(lock(&path, Duration::from_secs(20))?)
    }

    /// Everything an agent already has besides what Mytopus wrote.
    fn found(&self, connector: &dyn Connector, last: &Connection) -> Answer<Vec<Found>> {
        Ok(connector.find(&self.places.machine, &last.record)?)
    }

    /// What an agent should have now.
    fn brief(
        &self,
        brain: &Brain,
        connector: &dyn Connector,
        options: Options,
        last: &Connection,
    ) -> Brief {
        // If its files can't be read, making the plan fails too and says why.
        let own = self.found(connector, last).unwrap_or_default();
        // Without the notes, originals stay as they are.
        let taken = Taken::load(&self.places.home, brain.store).unwrap_or_default();
        let is_off = brain.config.sync.of(Kind::Instruction, &Source::Own) == Mode::Off;
        let mut own_rules = Vec::new();
        let mut instructions = BTreeMap::new();
        let mut left = Vec::new();
        for found in own {
            if !matches!(found.what, FoundItem::Instructions { .. }) {
                continue;
            }
            let thing = Thing::new(found, connector.name());
            let newer = match options.text && !is_off {
                true => taken.newer(brain.store, connector.id(), &thing),
                false => None,
            };
            if let Some((name, text)) = newer {
                if connector.can_reword(&self.places.machine, &thing.path, &text) {
                    // So it does not have to be in the Mytopus part as well.
                    own_rules.push(text.after.clone());
                    instructions.insert(thing.path, text);
                    continue;
                }
                left.push(format!(
                    "{} still says what “{name}” said before. Mytopus did not change it, because it \
                     could not be sure that nothing else changes with it. You can change it there \
                     yourself.",
                    thing.path.display()
                ));
            }
            own_rules.push(thing.text);
        }
        let mut brief = brief(
            brain.store,
            connector.id(),
            options,
            connector.limits(),
            &own_rules,
            &|id| self.known.name(&brain.config, id),
            program::target(&self.places.home),
        );
        brief.notes.extend(left);
        brief.wanted.instructions = instructions;
        brief.wanted.settled = settled(brain.store, &taken, connector.id(), options);
        brief
    }

    /// What an agent reads at the start of each chat anyway, from its own instruction files.
    /// Agents that Mytopus does not know read nothing by themselves.
    pub(crate) fn already_reads(
        &self,
        brain: &Brain,
        agent: &str,
        folder: Option<&Path>,
    ) -> AlreadyReads {
        let options = brain.config.agents.get(agent).copied();
        let all = self.agents_in(&brain.config);
        let connector = all.iter().find(|connector| connector.id() == agent);
        let (Some(options), Some(connector)) = (options, connector) else {
            return AlreadyReads::default();
        };
        let connector = &**connector;
        let last = self.connection(agent).unwrap_or_default();
        let text = self.brief(brain, connector, options, &last).wanted.text;
        let (rules, facts) = text.split_at(text.rfind(FACTS_HEADING).unwrap_or(text.len()));
        let mut rules = rules.to_owned();
        let projects = brain.config.folders.keys();
        let project = projects.filter(|project| folder.is_some_and(|f| f.starts_with(project)));
        let in_project =
            project.flat_map(|project| connector.find_in_project(&self.places.machine, project));
        let own = self.found(connector, &last).unwrap_or_default().into_iter();
        for found in own.chain(in_project) {
            if let FoundItem::Instructions { text: own } = found.what {
                rules.push('\n');
                rules.push_str(&own);
            }
        }
        AlreadyReads {
            facts: plain_words(&format!("{rules}\n{facts}")),
            rules: plain_words(&rules),
        }
    }

    fn plan(
        &self,
        connector: &dyn Connector,
        wanted: &Wanted,
        last: &Connection,
        notes: Vec<String>,
    ) -> Answer<Plan> {
        let machine = &self.places.machine;
        let mut plan = connector.plan(machine, wanted, &last.record)?;
        plan.notes.extend(notes);
        Ok(plan)
    }

    fn backups(&self, agent: &str) -> PathBuf {
        self.places.home.join("backups").join(agent)
    }

    fn apply(&self, agent: &str, plan: &Plan) -> Answer<()> {
        if !plan.changes.is_empty() || !plan.cleanup.is_empty() {
            apply(plan, &self.backups(agent))?;
        }
        Ok(())
    }

    /// Some agents also read the skills of others, and get only what they don't find there. So
    /// what they need can be different after another agent was connected or disconnected.
    fn look_at_others_again(&self, agent: &str) -> Answer<()> {
        for connector in self.agents_in(&Config::load(&self.places.home)?) {
            let id = connector.id();
            if id == agent || !self.connection_file(id).is_file() {
                continue;
            }
            let mut connection = self.connection(id)?;
            if !connection.wanted.is_empty() {
                connection.wanted.clear();
                self.save_connection(id, &connection)?;
            }
        }
        Ok(())
    }

    fn write_plan(&self, agent: &str, plan: &Plan, wanted: String) -> Answer<()> {
        if !plan.changes.is_empty() {
            let after = plan.changes.iter().map(|change| {
                let hash = |data: &Vec<u8>| hex(&Sha256::digest(data));
                (change.path.clone(), change.after.as_ref().map(hash))
            });
            let mut connection = self.connection(agent)?;
            connection.doing = Some(Doing {
                record: plan.record.clone(),
                files: after.collect(),
            });
            self.save_connection(agent, &connection)?;
        }
        self.apply(agent, plan)?;
        self.save_connection(
            agent,
            &Connection {
                record: plan.record.clone(),
                wanted,
                doing: None,
            },
        )
    }

    pub(crate) fn agents_list(&self) -> Answer<Agents> {
        self.brain(|brain| {
            let config = brain.config.clone();
            let status = Status::load(&self.places.home)?;
            let taken = Taken::load(&self.places.home, brain.store)?;
            let mut agents = Vec::new();
            for connector in self.agents_in(&config) {
                let id = connector.id();
                let detected = connector.detect(&self.places.machine);
                let options = config.agents.get(id).copied();
                let mut agent = Agent {
                    id: id.into(),
                    name: connector.name().into(),
                    installed: detected.installed,
                    connected: options.is_some(),
                    options,
                    can_be_unasked: connector.can_be_unasked(&self.places.machine),
                    last_used: self.last_used(id),
                    reviewed: taken.is_reviewed(id),
                    folder: config
                        .custom_agents
                        .get(id)
                        .map(|own| own.folder.display().to_string()),
                    outdated: false,
                    notes: detected.notes,
                    problem: status.agents.get(id).cloned(),
                };
                if let Some(options) = options.filter(|_| detected.installed) {
                    let last = self.connection(id)?;
                    let Brief { wanted, notes } = self.brief(brain, &*connector, options, &last);
                    match self.plan(&*connector, &wanted, &last, notes) {
                        Ok(plan) => {
                            agent.outdated = !plan.changes.is_empty();
                            agent.notes.extend(plan.notes);
                        }
                        Err(problem) => agent.problem = Some(problem),
                    }
                }
                agents.push(agent);
            }
            agents.extend(config.other_agents.iter().map(|(id, name)| Agent {
                id: id.clone(),
                name: name.clone(),
                installed: true,
                connected: true,
                options: None,
                can_be_unasked: false,
                last_used: self.last_used(id),
                // There is nothing to look at.
                reviewed: true,
                folder: None,
                outdated: false,
                notes: Vec::new(),
                problem: None,
            }));
            Ok(Agents { agents })
        })
    }

    /// A connector for the screens. Agents that the person added without a folder have none.
    fn known_agent(&self, id: &str) -> Answer<AnyAgent<'_>> {
        let config = Config::load(&self.places.home)?;
        if config.other_agents.contains_key(id) {
            return Err(ApiError::new(
                Code::NotAllowed,
                "Mytopus does not change the files of this agent.",
            )
            .hint("Its settings are in your hands, because Mytopus does not know this agent."));
        }
        let all = self.agents_in(&config).into_iter();
        let mut fitting = all.filter(|connector| connector.id() == id);
        fitting
            .next()
            .ok_or_else(|| ApiError::new(Code::NotFound, "Mytopus does not know this agent."))
    }

    /// What an agent gets if the person has not chosen yet. Nobody knows whether one that the
    /// person described reads what Mytopus writes.
    fn first_options(&self, config: &Config, id: &str) -> Options {
        if config.custom_agents.contains_key(id) {
            return Options {
                text: false,
                skills: false,
                tools: false,
                extras: false,
                start_note: false,
                unasked: false,
            };
        }
        Options::default()
    }

    fn plan_removal(&self, connector: &dyn Connector) -> Answer<Plan> {
        let last = self.connection(connector.id())?;
        Ok(connector.plan_removal(&self.places.machine, &last.record)?)
    }

    pub(crate) fn agents_preview(&self, request: PreviewRequest) -> Answer<Preview> {
        let connector = self.known_agent(&request.id)?;
        let connector = &*connector;
        let plan = if request.remove {
            // This works without the brain, because a computer that was removed from it should
            // be able to clean up.
            self.plan_removal(connector)?
        } else {
            self.brain(|brain| {
                let saved = brain.config.agents.get(&request.id).copied();
                let first = self.first_options(&brain.config, &request.id);
                let options = request.options.or(saved).unwrap_or(first);
                let last = self.connection(&request.id)?;
                let Brief { wanted, notes } = self.brief(brain, connector, options, &last);
                self.plan(connector, &wanted, &last, notes)
            })?
        };
        let changes = plan.changes.iter().map(|change| {
            let (before, after) = (change.before.as_deref(), change.after.as_deref());
            let mut lines = data_lines(before, after, MAX_AGENT_FILE);
            for line in &mut lines {
                // The agent's own logins can stand right next to a change.
                line.s = redact(&line.s);
            }
            ShownChange {
                path: change.path.display().to_string(),
                why: change.why.clone(),
                what: match (before, after) {
                    (None, _) => "new",
                    (_, None) => "removed",
                    _ => "changed",
                },
                diff: vec![FileDiff { file: None, lines }],
            }
        });
        Ok(Preview {
            changes: changes.collect(),
            notes: plan.notes.clone(),
            stamp: Mark::of_plan(&plan),
        })
    }

    pub(crate) fn agents_connect(&self, request: ConnectRequest) -> Answer<Notes> {
        let connector = self.known_agent(&request.id)?;
        let connector = &*connector;
        let (id, home) = (request.id.as_str(), &self.places.home);
        let mut options = request.options;
        // The person did not see this choice where it has no effect. So it is not remembered for the
        // day when it has one.
        options.unasked &= connector.can_be_unasked(&self.places.machine);
        self.check_ready()?;
        program::settle(home, &self.places.program)?;
        let _lock = self.hold_connections()?;
        let (notes, starts_keeping) = self.brain(|brain| {
            let last = self.connection(id)?;
            let Brief { wanted, notes } = self.brief(brain, connector, options, &last);
            let plan = self.plan(connector, &wanted, &last, notes)?;
            if Mark::of_plan(&plan) != request.stamp {
                return Err(changed_files(connector));
            }
            self.write_plan(id, &plan, Mark::of_wanted(&wanted))?;
            let is_new = !brain.config.agents.contains_key(id);
            Ok((plan.notes, is_new && keeps_chats(brain)))
        })?;
        Config::change(home, |config| config.agents.insert(id.into(), options))?;
        self.look_at_others_again(id)?;
        Status::change(home, |status| status.agents.remove(id))?;
        if starts_keeping {
            self.note_chats(Some(id))?;
        }
        self.signal.changed();
        Ok(Notes { notes })
    }

    pub(crate) fn agents_disconnect(&self, request: DisconnectRequest) -> Answer<Notes> {
        let connector = self.known_agent(&request.id)?;
        let connector = &*connector;
        let _lock = self.hold_connections()?;
        let plan = self.plan_removal(connector)?;
        if Mark::of_plan(&plan) != request.stamp {
            return Err(changed_files(connector));
        }
        self.disconnect(connector, &plan)?;
        self.signal.changed();
        Ok(Notes { notes: plan.notes })
    }

    fn disconnect(&self, connector: &dyn Connector, plan: &Plan) -> Answer<()> {
        let (id, home) = (connector.id(), &self.places.home);
        // This comes first. Whatever happens then, nothing comes in unseen after the next time that
        // the agent is connected.
        Taken::forget_agent(home, id)?;
        self.apply(id, plan)?;
        Config::change(home, |config| config.agents.remove(id))?;
        Status::change(home, |status| {
            status.agents.remove(id);
            status.chats.remove(id);
        })?;
        let record = self.connection_file(id);
        files::remove(&record).map_err(|e| ApiError::file(&record, &e))?;
        self.look_at_others_again(id)?;
        // The next connection starts with a new backup.
        let backups = self.backups(id);
        match fs::remove_dir_all(&backups) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(ApiError::file(&backups, &e)),
            _ => Ok(()),
        }
    }

    pub(crate) fn agents_disconnect_all(&self) -> Answer<Problems> {
        let problems = self.disconnect_all()?;
        self.signal.changed();
        let problems = problems.into_iter();
        Ok(Problems {
            problems: problems
                .map(|(agent, problem)| AgentProblem { agent, problem })
                .collect(),
        })
    }

    /// Take everything back that Mytopus wrote for any agent, for example before it is
    /// uninstalled. Returns what did not work, by the name of the agent.
    pub(crate) fn disconnect_all(&self) -> Answer<Vec<(String, ApiError)>> {
        let problems = self.disconnect_those(|_| true)?.into_iter();
        let problems = problems.map(|(agent, problem)| (agent.name().to_owned(), problem));
        Ok(problems.collect())
    }

    /// The same for agents that are not connected any more, because their brain was put aside.
    /// What does not work is said on the first page.
    pub(crate) fn disconnect_left_over(&self) -> Answer<()> {
        let problems = self.disconnect_those(|is_connected| !is_connected)?;
        Status::change(&self.places.home, |status| {
            for (agent, problem) in problems {
                status.agents.insert(agent.id().to_owned(), problem);
            }
        })
    }

    fn disconnect_those(
        &self,
        which: impl Fn(bool) -> bool,
    ) -> Answer<Vec<(AnyAgent<'_>, ApiError)>> {
        if !self.places.home.is_dir() {
            return Ok(Vec::new());
        }
        let _lock = self.hold_connections()?;
        let config = Config::load(&self.places.home)?;
        let mut problems = Vec::new();
        for connector in self.agents_in(&config) {
            let has_record = self.connection_file(connector.id()).is_file();
            let is_connected = config.agents.contains_key(connector.id());
            if !(has_record || is_connected) || !which(is_connected) {
                continue;
            }
            let plan = self.plan_removal(&*connector);
            let result = plan.and_then(|plan| self.disconnect(&*connector, &plan));
            if let Err(problem) = result {
                problems.push((connector, problem));
            }
        }
        Ok(problems)
    }

    /// Bring the files of all connected agents up to date, if they should have something else than
    /// the last time. What somebody changed in them by hand is left alone until then, and the
    /// list of agents shows it.
    pub(crate) fn refresh_agents(&self, brain: &Brain) -> Answer<()> {
        let agents = &brain.config.agents;
        if agents.is_empty() {
            return Ok(());
        }
        program::settle(&self.places.home, &self.places.program)?;
        let _lock = self.hold_connections()?;
        // Maybe another brain has moved in while this one waited, or an agent was disconnected.
        brain.store.check_place()?;
        let config = Config::load(&self.places.home)?;
        let agents = &config.agents;
        let problems = Status::load(&self.places.home)?.agents;
        for connector in self.agents_in(&config) {
            let id = connector.id();
            let Some(options) = agents.get(id).copied() else {
                continue;
            };
            if !connector.detect(&self.places.machine).installed {
                continue;
            }
            let result = self.refresh_agent(brain, &*connector, options);
            if problems.get(id) != result.as_ref().err() {
                Status::change(&self.places.home, |status| match result {
                    Ok(()) => status.agents.remove(id),
                    Err(problem) => status.agents.insert(id.into(), problem),
                })?;
            }
        }
        Ok(())
    }

    fn refresh_agent(
        &self,
        brain: &Brain,
        connector: &dyn Connector,
        options: Options,
    ) -> Answer<()> {
        let last = self.connection(connector.id())?;
        let Brief { wanted, notes } = self.brief(brain, connector, options, &last);
        let mark = Mark::of_wanted(&wanted);
        if mark == last.wanted {
            return Ok(());
        }
        let plan = self.plan(connector, &wanted, &last, notes)?;
        self.write_plan(connector.id(), &plan, mark)
    }

    /// What an agent already has, as the brain would keep it, and what lies for it in the folders
    /// of areas.
    pub(crate) fn things(&self, config: &Config, connector: &dyn Connector) -> Answer<Vec<Thing>> {
        let last = self.connection(connector.id())?;
        let found = self.found(connector, &last)?.into_iter();
        let mut things: Vec<Thing> = found.map(|f| Thing::new(f, connector.name())).collect();
        let is_rule = |thing: &&mut Thing| thing.kind == Kind::Instruction;
        if things.iter_mut().filter(is_rule).count() > 1 {
            for thing in things.iter_mut().filter(is_rule) {
                let file = thing.path.file_name().unwrap_or_default().to_string_lossy();
                thing.title = format!("{} ({file})", thing.title);
            }
        }
        for (folder, area) in &config.folders {
            for found in connector.find_in_project(&self.places.machine, folder) {
                let mut thing = Thing::new(found, connector.name());
                thing.area = Some(area.clone());
                things.push(thing);
            }
        }
        let mut in_file: BTreeMap<PathBuf, BTreeMap<String, usize>> = BTreeMap::new();
        for thing in things.iter_mut().filter(|thing| thing.kind == Kind::Fact) {
            thing.area = area_of_memory(config, &thing.path).map(str::to_owned);
            let titles = in_file.entry(thing.path.clone()).or_default();
            *titles.entry(thing.title.clone()).or_default() += 1;
        }
        for thing in things.iter_mut().filter(|thing| thing.kind == Kind::Fact) {
            if let Some(titles) = in_file.get(&thing.path) {
                thing.is_alone = titles.values().sum::<usize>() == 1;
                thing.is_double = titles.get(&thing.title).is_some_and(|count| *count > 1);
            }
        }
        Ok(things)
    }

    pub(crate) fn agents_look(&self, id: &str) -> Answer<Knows> {
        let connector = self.known_agent(id)?;
        let connector = &*connector;
        let config = Config::load(&self.places.home)?;
        let things = self.things(&config, connector)?;
        let (known, taken) = self.brain(|brain| {
            let taken = Taken::load(&self.places.home, brain.store)?;
            let (now, earlier) = (known_senses(brain), Earlier::new(brain.store));
            let is_known = |thing: &Thing| {
                now.contains(&thing.own_sense(id)) || earlier.has(brain.store, id, thing)
            };
            Ok((things.iter().map(is_known).collect::<Vec<_>>(), taken))
        })?;
        let who = Who::Import { agent: id.into() };
        let found = things.into_iter().zip(known).map(|(thing, known)| {
            let mut shown = ShownThing {
                key: thing.key(),
                kind: kind_name(thing.kind),
                title: thing.title.clone(),
                preview: redact(&preview(thing.kind, &thing.text)),
                path: thing.path.display().to_string(),
                source: ShownSource::of(&thing.from),
                area: thing.area.clone(),
                left: taken.is_left(&thing.place()),
                known,
                reasons: Vec::new(),
                files: match thing.kind {
                    Kind::Skill => thing.files.keys().cloned().collect(),
                    _ => Vec::new(),
                },
                problem: thing.problem.map(Into::into),
            };
            let draft = thing.draft(id, mytopus_core::spaces::PERSONAL);
            match draft.dry_run(&who) {
                Ok(reasons) => shown.reasons = reasons,
                Err(e) => shown.problem = shown.problem.or_else(|| Some(e.to_string())),
            }
            shown
        });
        Ok(Knows {
            found: found.collect(),
        })
    }

    pub(crate) fn agents_bring_in(&self, request: BringInRequest) -> Answer<BroughtIn> {
        let connector = self.known_agent(&request.id)?;
        let connector = &*connector;
        let config = Config::load(&self.places.home)?;
        let mut things = self.things(&config, connector)?;
        let mut taken = Vec::new();
        things.retain(|thing| {
            let key = thing.key();
            if request.left.contains(&key) {
                taken.push(Decided {
                    place: thing.place(),
                    area: thing.area.clone(),
                    sense: thing.own_sense(&request.id),
                    files: BTreeMap::new(),
                    item: None,
                });
            }
            request.keys.contains(&key) && thing.problem.is_none()
        });
        let who = Who::Import {
            agent: request.id.clone(),
        };
        let mut result = BroughtIn {
            saved: 0,
            waiting: 0,
            skipped: Vec::new(),
        };
        self.own_brain(|brain| {
            let mut known = known_senses(brain);
            let earlier = Earlier::new(brain.store);
            let members = &brain.store.state().membership.members;
            let me = members.get(brain.store.me());
            let computer = me.map_or_else(String::new, |m| m.name.clone());
            for mut thing in things {
                let area = thing.area.clone().unwrap_or_else(|| request.area.clone());
                let mut decided = Decided {
                    place: thing.place(),
                    area: thing.area.clone(),
                    sense: thing.own_sense(&request.id),
                    files: thing.on_disk(),
                    item: None,
                };
                let is_new = known.insert(thing.own_sense(&request.id))
                    && !earlier.has(brain.store, &request.id, &thing);
                let is_taken = |title: &str| {
                    let store = &brain.store;
                    let agent = Some(request.id.as_str());
                    thing.kind != Kind::Fact
                        && store.find_named(thing.kind, &area, title, agent).is_some()
                };
                if is_new && thing.kind == Kind::Instruction && is_taken(&thing.title) {
                    // The same agent on another computer has instructions of its own.
                    thing.title = format!("{} on {computer}", thing.title);
                }
                let title = thing.title.clone();
                let why = if !is_new {
                    Some("It is already in your brain.".to_owned())
                } else if is_taken(&title) {
                    Some("There is already something else with this name.".to_owned())
                } else {
                    let has_own_area = thing.area.is_some();
                    let mut draft = thing.draft(&request.id, &request.area);
                    draft.ask = draft.dry_run(&who).is_ok_and(|reasons| !reasons.is_empty());
                    match brain.store.save(&who, draft) {
                        Ok(saved) => {
                            result.waiting += usize::from(saved.waiting);
                            // Nothing new was saved if it was there already.
                            let view = brain.store.view(&Who::Person, &saved.id);
                            let last = || view.and_then(|view| view.heads.last().cloned());
                            let version = saved.version.or_else(last);
                            decided.item = Some((saved.id, version));
                            taken.push(decided);
                            None
                        }
                        Err(BrainError::NoArea) if has_own_area => {
                            Some("The area of its folder is not there any more.".to_owned())
                        }
                        Err(e @ (BrainError::Store(_) | BrainError::NoArea)) => {
                            return Err(e.into());
                        }
                        Err(e) => Some(e.to_string()),
                    }
                };
                match why {
                    None => result.saved += 1,
                    Some(why) => result.skipped.push(Skipped { title, why }),
                }
            }
            Taken::review(
                &self.places.home,
                brain.store,
                &request.id,
                &request.area,
                taken,
            )
        })?;
        self.signal.changed();
        Ok(result)
    }

    /// The folder that the person chose for an agent, if Mytopus may look through it.
    fn read_folder(&self, config: &Config, text: &str) -> Answer<PathBuf> {
        let text = text.trim();
        let path = PathBuf::from(text);
        if !path.is_absolute() {
            return Err(
                ApiError::invalid(format!("“{text}” is not the full path of a folder."))
                    .hint("Choose the folder on the screen, or copy its full path."),
            );
        }
        let Some(real) = real_path(&path).filter(|real| real.is_dir()) else {
            return Err(ApiError::invalid(format!("There is no folder “{text}”."))
                .hint("Look whether the name is right."));
        };
        let true_place = |path: &Path| real_path(path).unwrap_or_else(|| path.to_owned());
        let (home, own) = (&self.places.machine.home, &self.places);
        if true_place(home).starts_with(&real) || real.parent().is_none() {
            return Err(ApiError::invalid(
                "This folder is too large. It holds much more than an agent.",
            )
            .hint("Choose the folder in which only this agent keeps its things."));
        }
        let is_own = [&own.home, &own.brain].into_iter().any(|own| {
            let own = true_place(own);
            real.starts_with(&own) || own.starts_with(&real)
        });
        if is_own {
            return Err(
                ApiError::invalid("Mytopus keeps its own things in this folder.")
                    .hint("Choose the folder of the agent."),
            );
        }
        for agent in self.agents_in(config) {
            let folder = agent.detect(&own.machine).folder;
            let folder = folder.map(|folder| true_place(&folder));
            // Some agents have no folder of their own.
            let folder = folder.filter(|folder| !true_place(home).starts_with(folder));
            if folder.is_some_and(|f| real.starts_with(&f) || f.starts_with(&real)) {
                return Err(
                    ApiError::invalid(format!("This folder belongs to {}.", agent.name()))
                        .hint("Look for it in the list of agents."),
                );
            }
        }
        Ok(real)
    }

    pub(crate) fn agents_other(&self, request: OtherRequest) -> Answer<Other> {
        self.check_ready()?;
        let name = request
            .name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(ApiError::invalid("The agent needs a short name."));
        }
        let program = program::settle(&self.places.home, &self.places.program)?;
        let id = format!("other-{}", slug(&name));
        let is_same = |known: &str| known.to_lowercase() == name.to_lowercase();
        let is_known = self.known.connectors.iter().any(|c| is_same(c.name()));
        let is_new = |config: &Config| {
            !is_known
                && !config.other_agents.contains_key(&id)
                && !config.custom_agents.contains_key(&id)
        };
        let config = Config::load(&self.places.home)?;
        let folder = request.folder.as_deref().filter(|f| !f.trim().is_empty());
        let folder = folder.filter(|_| is_new(&config));
        let folder = folder.map(|f| self.read_folder(&config, f)).transpose()?;
        // There may have been another one with this name, in another folder.
        if is_new(&config) {
            Taken::forget_agent(&self.places.home, &id)?;
        }
        let is_added = Config::change(&self.places.home, |config| {
            if !is_new(config) {
                return false;
            }
            let name = name.clone();
            match folder {
                Some(folder) => {
                    let own = Custom { name, folder };
                    drop(config.custom_agents.insert(id.clone(), own));
                }
                None => drop(config.other_agents.insert(id.clone(), name)),
            }
            true
        })?;
        if !is_added {
            return Err(
                ApiError::new(Code::Exists, "There is already an agent with this name.")
                    .hint("Look for it in the list of agents."),
            );
        }
        let text = text_for(&program, &id);
        Ok(Other { id, text })
    }

    /// The text for the settings of an agent that the person added, once more.
    pub(crate) fn agents_text(&self, id: &str) -> Answer<Other> {
        let config = Config::load(&self.places.home)?;
        if !config.other_agents.contains_key(id) && !config.custom_agents.contains_key(id) {
            return Err(ApiError::not_found());
        }
        let program = program::settle(&self.places.home, &self.places.program)?;
        Ok(Other {
            id: id.into(),
            text: text_for(&program, id),
        })
    }

    pub(crate) fn agents_forget(&self, id: &str) -> Answer<()> {
        if self.known.connector(id).is_ok() {
            return Err(ApiError::new(
                Code::NotAllowed,
                "Mytopus knows this agent, so it stays in the list.",
            )
            .hint("You can disconnect it instead."));
        }
        let removed = Config::change(&self.places.home, |config| {
            if config.agents.contains_key(id) {
                return Err(
                    ApiError::new(Code::NotAllowed, "This agent is still connected.").hint(
                        "Disconnect it first. Then Mytopus takes its own things out of the folder.",
                    ),
                );
            }
            let is_other = config.other_agents.remove(id).is_some();
            let is_custom = config.custom_agents.remove(id).is_some();
            Ok(is_other || is_custom)
        })??;
        Taken::forget_agent(&self.places.home, id)?;
        if removed {
            Ok(())
        } else {
            Err(ApiError::not_found())
        }
    }

    fn use_file(&self, agent: &str) -> PathBuf {
        self.places.home.join("used").join(slug(agent))
    }

    fn last_used(&self, agent: &str) -> Option<i64> {
        let data = files::read(&self.use_file(agent), 100).ok().flatten()?;
        std::str::from_utf8(&data).ok()?.trim().parse().ok()
    }

    /// Remember that an agent just used its memory.
    pub(crate) fn note_use(&self, agent: &str) {
        let every = i64::try_from(NOTE_USE_EVERY.as_millis()).unwrap_or(i64::MAX);
        if self.last_used(agent).is_none_or(|at| now_ms() - at > every) {
            // Nobody misses this if it does not work.
            let _ = files::replace(&self.use_file(agent), now_ms().to_string().as_bytes());
        }
    }

    /// All logins that tool connections in the brain need, by their labels.
    fn needed_secrets(&self) -> Answer<BTreeMap<String, Needed>> {
        self.brain(|brain| {
            let mut all: BTreeMap<String, Needed> = BTreeMap::new();
            let views = brain.store.views(&Who::Person);
            for tool in views.iter().filter_map(tool_in) {
                for label in secrets::labels(&tool) {
                    let needed = all.entry(label).or_default();
                    needed.tools.push(tool.name.clone());
                    needed.receivers.insert(receiver(&tool));
                }
            }
            Ok(all)
        })
    }

    pub(crate) fn secrets_list(&self) -> Answer<Secrets> {
        let keychain = keychain::open(&self.places.home)?;
        let mut secrets = Vec::new();
        for (name, needed) in self.needed_secrets()? {
            let mut saved = true;
            for receiver in &needed.receivers {
                saved &= saved_login(&*keychain, &name, receiver)?.is_some();
            }
            secrets.push(ShownSecret {
                name,
                tools: needed.tools,
                saved,
            });
        }
        Ok(Secrets { secrets })
    }

    pub(crate) fn secrets_set(&self, request: SetSecret) -> Answer<()> {
        if request.value.trim().is_empty() {
            return Err(ApiError::invalid("This field is empty."));
        }
        let needed = self.needed_secrets()?;
        let needed = needed.get(&request.name).ok_or_else(ApiError::not_found)?;
        let mut receivers = needed.receivers.iter();
        let (Some(receiver), None) = (receivers.next(), receivers.next()) else {
            let message = "Different tool connections have this name.";
            let hint =
                "Give each of them its own name first, so that only the right one gets this login.";
            return Err(ApiError::new(Code::NotAllowed, message).hint(hint));
        };
        let saved = Zeroizing::new(format!("{receiver} {}", request.value.trim()));
        let keychain = keychain::open(&self.places.home)?;
        Ok(keychain.set(&keychain_name(&request.name), &saved)?)
    }

    pub(crate) fn secrets_delete(&self, request: NamedSecret) -> Answer<()> {
        let keychain = keychain::open(&self.places.home)?;
        Ok(keychain.delete(&keychain_name(&request.name))?)
    }

    /// A tool connection got a new name, so its logins on this computer get it too.
    pub(crate) fn rename_secrets(&self, old: &str, new: &str) -> Answer<()> {
        let needed = self.needed_secrets()?;
        let keychain = keychain::open(&self.places.home)?;
        for label in needed.keys() {
            let Some(rest) = label.strip_prefix(new).and_then(|r| r.strip_prefix('/')) else {
                continue;
            };
            let (from, to) = (format!("{old}/{rest}"), keychain_name(label));
            if keychain.get(&to)?.is_none()
                && let Some(login) = keychain.get(&keychain_name(&from))?
            {
                keychain.set(&to, &login)?;
                if !needed.contains_key(&from) {
                    keychain.delete(&keychain_name(&from))?;
                }
            }
        }
        Ok(())
    }

    /// Delete logins from the keychain that no tool connection needs any more.
    pub(crate) fn drop_secrets(&self, labels: &BTreeSet<String>) -> Answer<()> {
        if labels.is_empty() {
            return Ok(());
        }
        let needed = self.needed_secrets()?;
        let keychain = keychain::open(&self.places.home)?;
        for label in labels.iter().filter(|l| !needed.contains_key(*l)) {
            keychain.delete(&keychain_name(label))?;
        }
        Ok(())
    }

    /// A tool connection of an agent with its logins filled in.
    pub(crate) fn ready_tool(&self, agent: &str, name: &str) -> Answer<Ready> {
        let tool = self.brain(|brain| {
            check_connected(&brain.config, agent)?;
            let tools = tools_for(brain.store, agent).into_iter();
            let missing = || {
                let message = format!("The tool connection “{name}” is not there for this agent.");
                ApiError::new(Code::NotFound, message)
            };
            tools
                .into_iter()
                .find(|t| t.name == name)
                .ok_or_else(missing)
        })?;
        let keychain = keychain::open(&self.places.home)?;
        let receiver = receiver(&tool);
        let login = |label: &str| {
            let login = saved_login(&*keychain, label, &receiver).ok().flatten();
            login.map(|login| login.to_string())
        };
        secrets::fill_in(&tool, login).map_err(|label| {
            let message = format!("The login “{label}” is not saved on this computer.");
            ApiError::new(Code::NotFound, message)
                .hint("The person can enter it in the Mytopus app.")
        })
    }

    /// Bring the brain folder and the agents' files up to date at once, so that an erased text
    /// disappears from them.
    pub(crate) fn clean_after_erasing(&self) {
        // If something fails here, the work in the background tries again and reports it.
        let _ = self.own_brain(|brain| {
            let _ = folder::sync_with(
                brain.store,
                &self.places.brain,
                brain.config.asks_about_facts(),
            );
            let _ = self.record_history(brain);
            self.refresh_agents(brain)
        });
    }

    /// Where these texts still are: in files of the agents and in saved chats. `texts` are made
    /// with [`plain_words`].
    pub(crate) fn where_seen(&self, texts: &BTreeSet<String>) -> Vec<StillSeen> {
        // Very short texts are everywhere.
        let texts: Vec<&String> = texts.iter().filter(|t| t.len() >= 8).collect();
        let has = |text: &str| {
            let words = plain_words(text);
            texts.iter().any(|t| words.contains(t.as_str()))
        };
        let mut seen: Vec<StillSeen> = Vec::new();
        if texts.is_empty() {
            return seen;
        }
        let config = Config::load(&self.places.home).unwrap_or_default();
        for connector in self.agents_in(&config) {
            for thing in self.things(&config, &*connector).unwrap_or_default() {
                let mut files = thing.files.values();
                let is_in_file = files.any(|data| std::str::from_utf8(data).is_ok_and(has));
                let place = StillSeen {
                    agent_name: connector.name().into(),
                    path: thing.path.display().to_string(),
                };
                if (is_in_file || has(&thing.text)) && !seen.contains(&place) {
                    seen.push(place);
                }
            }
        }
        let in_chats = self.own_brain(|brain| {
            let chats = Chats::new(brain.store, brain.ring);
            let show = brain.show();
            let mut found = Vec::new();
            for info in chats.list(&Who::Person)? {
                let Ok((info, messages)) = chats.read(&Who::Person, &info.id) else {
                    continue;
                };
                if messages.iter().any(|m| has(&m.text)) {
                    found.push(StillSeen {
                        agent_name: format!("Saved chat of {}", show.agent(&info.agent)),
                        path: info.title,
                    });
                }
            }
            Ok(found)
        });
        seen.extend(in_chats.unwrap_or_default());
        seen
    }
}

fn changed_files(connector: &dyn Connector) -> ApiError {
    let message = format!(
        "The files of {} were changed in the meantime. Nothing was written.",
        connector.name()
    );
    ApiError::new(Code::Changed, message).hint("Look at the changes again, then decide.")
}
