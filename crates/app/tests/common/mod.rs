//! Pretend computers. Each one is a Mytopus with folders of its own, and with a made-up agent.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use mytopus_agents::{
    AgentError, Change, ChatReader, ChatRef, Connector, Detected, Found, FoundItem, Limits,
    Machine, Os, Plan, Record, Skill, Source, Tool, Transport, Wanted,
};
use mytopus_app::{ApiError, App, Known, Places};
use mytopus_core::chat::{Chat, Message, Role};
use serde_json::{Value, json};
use tempfile::TempDir;

pub const AGENT: &str = "testy";

pub struct Computer {
    pub app: App,
    pub dir: TempDir,
}

impl Computer {
    /// A computer on which Mytopus was just installed.
    pub fn new() -> Self {
        Self::with(Known {
            connectors: vec![Box::new(Testy)],
            readers: vec![Box::new(Testy)],
        })
    }

    pub fn with(known: Known) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::create_dir_all(path("user/.testy")).unwrap();
        fs::create_dir(path("home")).unwrap();
        // Never touch the real keychain.
        fs::write(path("home/keychain"), "file\n").unwrap();
        fs::write(path("program"), "the program").unwrap();
        let places = Places {
            home: path("home"),
            brain: path("user/Mytopus"),
            machine: Machine {
                os: if cfg!(windows) {
                    Os::Windows
                } else {
                    Os::Linux
                },
                home: path("user"),
                vars: BTreeMap::new(),
            },
            program: path("program"),
        };
        Self {
            app: App::with_agents(places, known),
            dir,
        }
    }

    /// Close Mytopus and start it again.
    pub fn restart(&mut self) {
        let known = Known {
            connectors: vec![Box::new(Testy)],
            readers: vec![Box::new(Testy)],
        };
        self.app = App::with_agents(self.app.places().clone(), known);
    }

    /// A computer with a new brain.
    pub fn ready(name: &str) -> Self {
        let computer = Self::new();
        computer.ask("setup.create", json!({"computer_name": name}));
        computer
    }

    /// A place for the copy that the test's computers share.
    pub fn place(folder: &TempDir) -> Value {
        json!({"type": "folder", "path": folder.path().display().to_string()})
    }

    /// Let another computer in, as a person would do it.
    pub fn invite(&self, name: &str, place: &Value) -> Self {
        let other = Self::new();
        self.let_in(&other, name, place);
        other
    }

    pub fn let_in(&self, other: &Self, name: &str, place: &Value) {
        self.bring_in(other, name, place, false);
    }

    /// Let another computer in that may have a brain already, which is put aside then.
    pub fn bring_in(&self, other: &Self, name: &str, place: &Value, put_aside: bool) {
        let code = self.ask("computers.add_start", json!({}));
        assert!(code["qr"].as_str().unwrap().starts_with("<svg"));
        let status = || self.ask("computers.add_status", json!({}));
        assert_eq!(
            status(),
            json!({"state": "waiting", "name": null, "check": null})
        );
        let typed = code["code"].as_str().unwrap().to_lowercase();
        other.ask(
            "setup.join_start",
            json!({"code": typed, "place": place, "computer_name": name, "put_aside": put_aside}),
        );
        let joined = || other.ask("setup.join_status", json!({}));
        assert_eq!(joined(), json!({"state": "waiting", "check": null}));
        let asking = status();
        let check = &asking["check"];
        // The name comes from the other side, so it could be a trap.
        assert_eq!(
            asking,
            json!({"state": "asking", "name": null, "check": check})
        );
        assert_eq!(joined(), json!({"state": "asking", "check": check}));
        let yes = json!({"yes": true, "check": check});
        other.ask("setup.join_answer", yes.clone());
        assert_eq!(joined(), json!({"state": "waiting", "check": check}));
        let done = json!({"state": "done", "name": name, "check": null});
        assert_eq!(self.ask("computers.add_answer", yes), done);
        assert_eq!(status(), done);
        for _ in 0..2 {
            assert_eq!(joined(), json!({"state": "ready", "check": null}));
        }
    }

    /// Both computers show their number, and nobody has said anything yet. Returns the number.
    pub fn meet(&self, other: &Self, name: &str, place: &Value) -> Value {
        let code = self.ask("computers.add_start", json!({}))["code"].clone();
        let request = json!({"code": code, "place": place, "computer_name": name});
        other.ask("setup.join_start", request);
        other.ask("setup.join_status", json!({}));
        let here = self.ask("computers.add_status", json!({}));
        let there = other.ask("setup.join_status", json!({}));
        assert_eq!(there, json!({"state": "asking", "check": here["check"]}));
        here["check"].clone()
    }

    /// The names of the computers that belong to the brain, this one first.
    pub fn names(&self) -> Vec<String> {
        let list = self.ask("computers.list", json!({}));
        let list = list["computers"].as_array().unwrap().iter();
        let present = list.filter(|c| c["removed"] == json!(false));
        present
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// What this computer knows about one with this name.
    pub fn computer(&self, name: &str) -> Value {
        let list = self.ask("computers.list", json!({}));
        let mut list = list["computers"].as_array().unwrap().iter();
        list.find(|c| c["name"] == name).unwrap().clone()
    }

    pub fn id_of(&self, name: &str) -> String {
        self.computer(name)["id"].as_str().unwrap().to_owned()
    }

    /// The ids of all notices that this computer shows.
    pub fn notices(&self) -> Vec<String> {
        let state = self.state();
        let list = state["notices"].as_array().unwrap().iter();
        let ids = list.map(|notice| notice["id"].as_str().unwrap().to_owned());
        ids.collect()
    }

    /// Somebody copies all files of Mytopus to another computer.
    pub fn copied(&self) -> Self {
        let mut other = Self::new();
        let [from, to] = [&self.dir, &other.dir].map(|dir| dir.path().join("home"));
        for entry in walkdir::WalkDir::new(&from).min_depth(1) {
            let entry = entry.unwrap();
            let path = to.join(entry.path().strip_prefix(&from).unwrap());
            if entry.file_type().is_dir() {
                fs::create_dir_all(path).unwrap();
            } else {
                fs::copy(entry.path(), path).unwrap();
            }
        }
        other.restart();
        other
    }

    /// Get the brain back with the recovery kit. Returns the names of the computers that Mytopus
    /// asks about. Those in `gone` are shut out.
    pub fn recover(&self, name: &str, key: &Value, place: &Value, gone: &[&str]) -> Vec<String> {
        let open = json!({"key": key, "place": place, "put_aside": true});
        let answer = self.ask("setup.recover_open", open);
        let computers = answer["computers"].as_array().unwrap();
        let name_of = |computer: &Value| computer["name"].as_str().unwrap().to_owned();
        let remove = computers.iter().filter(|c| gone.contains(&&*name_of(c)));
        let remove: Vec<&Value> = remove.map(|c| &c["id"]).collect();
        assert_eq!(remove.len(), gone.len());
        let answer = json!({"computer_name": name, "remove": remove});
        self.ask("setup.recover", answer);
        computers.iter().map(name_of).collect()
    }

    pub fn ask(&self, method: &str, params: Value) -> Value {
        match self.app.call(method, params) {
            Ok(answer) => answer,
            Err(e) => panic!("{method}: {e:?}"),
        }
    }

    pub fn fail(&self, method: &str, params: Value) -> ApiError {
        match self.app.call(method, params) {
            Ok(answer) => panic!("{method} should fail, but answered {answer}"),
            Err(e) => {
                let is_sentence = e.message.ends_with(['.', '!', '?']);
                assert!(is_sentence, "{method}: {}", e.message);
                e
            }
        }
    }

    pub fn state(&self) -> Value {
        self.ask("state", json!({}))
    }

    /// Save something as the person, and return its id.
    pub fn save(&self, kind: &str, title: &str, text: &str) -> String {
        let answer = self.ask(
            "items.save",
            json!({"kind": kind, "area": "personal", "title": title, "text": text}),
        );
        answer["id"].as_str().unwrap().to_owned()
    }

    /// The id of the entry with this title.
    pub fn id_with(&self, title: &str) -> String {
        let list = self.ask("items.list", json!({}));
        let mut items = list["items"].as_array().unwrap().iter();
        let item = items.find(|item| item["title"] == title).unwrap();
        item["id"].as_str().unwrap().to_owned()
    }

    pub fn titles(&self) -> Vec<String> {
        let list = self.ask("items.list", json!({}));
        let titles = list["items"].as_array().unwrap().iter();
        let mut titles: Vec<String> = titles
            .map(|i| i["title"].as_str().unwrap().to_owned())
            .collect();
        titles.sort();
        titles
    }

    /// A path in the folder of the made-up agent.
    pub fn testy(&self, path: &str) -> PathBuf {
        self.dir.path().join("user/.testy").join(path)
    }

    pub fn write_testy(&self, path: &str, text: &str) {
        let path = self.testy(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn read_testy(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.testy(path)).ok()
    }

    /// Everything in the folder of the made-up agent.
    pub fn all_of_testy(&self) -> BTreeMap<String, String> {
        let root = self.testy("");
        let files = walkdir::WalkDir::new(&root).into_iter().map(Result::unwrap);
        files
            .filter(|f| f.file_type().is_file())
            .map(|f| {
                let name = f.path().strip_prefix(&root).unwrap();
                let name = name.to_str().unwrap().replace('\\', "/");
                (name, fs::read_to_string(f.path()).unwrap())
            })
            .collect()
    }

    pub fn all_options() -> Value {
        json!({
            "text": true, "skills": true, "tools": true, "extras": true, "start_note": true,
            "unasked": true,
        })
    }

    /// Connect the made-up agent. Returns the notes.
    pub fn connect(&self, options: &Value) -> Value {
        self.connect_agent(AGENT, options)
    }

    pub fn connect_agent(&self, agent: &str, options: &Value) -> Value {
        let preview = self.ask("agents.preview", json!({"id": agent, "options": options}));
        let answer = self.ask(
            "agents.connect",
            json!({"id": agent, "options": options, "stamp": preview["stamp"]}),
        );
        answer["notes"].clone()
    }

    pub fn disconnect_agent(&self, agent: &str) {
        let preview = self.ask("agents.preview", json!({"id": agent, "remove": true}));
        let request = json!({"id": agent, "stamp": preview["stamp"]});
        self.ask("agents.disconnect", request);
    }
}

/// A made-up agent that keeps everything in `.testy`:
/// `RULES.md`, `skills/`, `tools.json`, `memory/`, `themes/` and `chats/`.
/// Its account brings skills into `account/`, plugins have theirs in `plugins/<name>/`, and
/// commands are in `commands/`. In a project it reads `TESTY.md` and `.testy/skills/`.
pub struct Testy;

const START: &str = "<!-- mytopus -->\n";
const END: &str = "<!-- /mytopus -->\n";

fn read(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok()
}

/// Files below a folder, by their path relative to it.
fn below(root: &Path) -> BTreeMap<String, PathBuf> {
    let files = walkdir::WalkDir::new(root).into_iter().flatten();
    files
        .filter(|f| f.file_type().is_file())
        .map(|f| {
            let name = f.path().strip_prefix(root).unwrap().to_str().unwrap();
            (name.replace('\\', "/"), f.path().to_owned())
        })
        .collect()
}

fn hash(data: &[u8]) -> String {
    let hash = sha2::Digest::finalize(sha2::Digest::chain_update(
        <sha2::Sha256 as sha2::Digest>::new(),
        data,
    ));
    mytopus_core::ids::hex(&hash)
}

/// All skills in a folder, with the folder of each.
fn skills_in(folder: &Path) -> Vec<(PathBuf, Skill)> {
    let mut skills: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for (name, path) in below(folder) {
        let (skill, file) = name.split_once('/').unwrap();
        let files = skills.entry(skill.into()).or_default();
        files.insert(file.into(), read(&path).unwrap());
    }
    let skills = skills.into_iter();
    skills
        .map(|(name, files)| (folder.join(&name), Skill { name, files }))
        .collect()
}

/// The person's own part of `RULES.md`.
fn own_rules(text: &str) -> String {
    match (text.split_once(START), text.split_once(END)) {
        (Some((before, _)), Some((_, after))) => format!("{before}{after}"),
        _ => text.into(),
    }
}

fn root(machine: &Machine) -> PathBuf {
    machine.home.join(".testy")
}

/// Files that should be there, `None` for files that should not.
type Files = BTreeMap<PathBuf, Option<Vec<u8>>>;

fn plan(root: &Path, files: Files, last: &Record, record: Record) -> Plan {
    let own = last.files.keys().chain(record.files.keys()).cloned();
    let own: Vec<PathBuf> = own.collect();
    let cleanup = own.iter().filter_map(|p| p.parent().map(Into::into));
    let changes = files.into_iter().filter_map(|(path, after)| {
        let before = read(&path);
        let why = if after.is_some() { "Adds" } else { "Removes" };
        (before != after).then(|| Change {
            why: format!("{why} what Mytopus knows"),
            path,
            before,
            after,
        })
    });
    Plan {
        changes: changes.collect(),
        record,
        notes: Vec::new(),
        places: vec![root.into()],
        cleanup: cleanup.collect(),
        own,
    }
}

impl Connector for Testy {
    fn id(&self) -> &'static str {
        AGENT
    }

    fn name(&self) -> &'static str {
        "Testy"
    }

    fn limits(&self) -> Limits {
        Limits {
            bytes: 4000,
            lines: 100,
        }
    }

    fn detect(&self, machine: &Machine) -> Detected {
        Detected {
            installed: root(machine).is_dir(),
            folder: Some(root(machine)),
            notes: Vec::new(),
        }
    }

    fn plan(&self, machine: &Machine, wanted: &Wanted, last: &Record) -> Result<Plan, AgentError> {
        let root = root(machine);
        let mut files: Files = last.files.keys().map(|p| (p.clone(), None)).collect();
        let mut record = Record::default();

        let rules = root.join("RULES.md");
        let own = own_rules(&String::from_utf8(read(&rules).unwrap_or_default()).unwrap());
        let text = match wanted.text.is_empty() {
            true => own,
            false => format!("{own}{START}{}\n{END}", wanted.text.trim_end()),
        };
        files.insert(rules, (!text.is_empty()).then(|| text.into_bytes()));

        let path = root.join("tools.json");
        let mut tools: BTreeMap<String, Value> = match read(&path) {
            Some(data) => serde_json::from_slice(&data).map_err(|_| AgentError::Unknown {
                path: path.clone(),
                why: "it is damaged".into(),
            })?,
            None => BTreeMap::new(),
        };
        tools.retain(|name, _| !last.tools.contains(name));
        let program = wanted.program.display().to_string();
        tools.insert("mytopus".into(), json!({"command": program}));
        record.tools.push("mytopus".into());
        for tool in &wanted.tools {
            tools.insert(
                tool.name.clone(),
                serde_json::to_value(&tool.transport).unwrap(),
            );
            record.tools.push(tool.name.clone());
        }
        files.insert(path, Some(serde_json::to_vec_pretty(&tools).unwrap()));

        let skills = wanted.skills.iter().flat_map(|skill| {
            let folder = root.join("skills").join(&skill.name);
            skill.files.iter().map(move |(p, d)| (folder.join(p), d))
        });
        let extras = wanted.files.iter().map(|(p, d)| (root.join(p), d));
        for (path, data) in skills.chain(extras) {
            let there = read(&path).map(|there| hash(&there));
            match (last.files.get(&path), there) {
                (None, Some(_)) => continue, // It belongs to the person.
                (Some(ours), Some(there)) if *ours != there && there != hash(data) => {
                    // They have changed it.
                    record.files.insert(path.clone(), ours.clone());
                    files.remove(&path);
                    continue;
                }
                _ => {}
            }
            record.files.insert(path.clone(), hash(data));
            files.insert(path, Some(data.clone()));
        }
        Ok(plan(&root, files, last, record))
    }

    fn plan_removal(&self, machine: &Machine, last: &Record) -> Result<Plan, AgentError> {
        let root = root(machine);
        let mut files: Files = last.files.keys().map(|p| (p.clone(), None)).collect();
        let rules = root.join("RULES.md");
        if let Some(data) = read(&rules) {
            let own = own_rules(&String::from_utf8(data).unwrap());
            files.insert(rules, (!own.is_empty()).then(|| own.into_bytes()));
        }
        let path = root.join("tools.json");
        if let Some(data) = read(&path) {
            let mut tools: BTreeMap<String, Value> = serde_json::from_slice(&data).unwrap();
            tools.retain(|name, _| !last.tools.contains(name));
            let text = serde_json::to_vec_pretty(&tools).unwrap();
            files.insert(path, (!tools.is_empty()).then_some(text));
        }
        Ok(plan(&root, files, last, Record::default()))
    }

    fn find(&self, machine: &Machine, last: &Record) -> Result<Vec<Found>, AgentError> {
        let root = root(machine);
        let mut found = Vec::new();
        let mut push = |origin: PathBuf, from, what| found.push(Found { origin, from, what });
        for (folder, skill) in skills_in(&root.join("skills")) {
            let is_ours = |(name, data): (&String, &Vec<u8>)| {
                last.files.get(&folder.join(name)) == Some(&hash(data))
            };
            if !skill.files.iter().all(is_ours) {
                push(folder, Source::Own, FoundItem::Skill(skill));
            }
        }
        for (folder, skill) in skills_in(&root.join("account")) {
            push(folder, Source::Account, FoundItem::Skill(skill));
        }
        let plugins = fs::read_dir(root.join("plugins")).into_iter().flatten();
        for plugin in plugins.flatten() {
            let from = Source::Plugin(plugin.file_name().into_string().unwrap());
            for (folder, skill) in skills_in(&plugin.path()) {
                push(folder, from.clone(), FoundItem::Skill(skill));
            }
        }
        for (name, path) in below(&root.join("commands")) {
            let files = BTreeMap::from([("SKILL.md".into(), read(&path).unwrap())]);
            let name = name.trim_end_matches(".md").into();
            push(
                path,
                Source::Command,
                FoundItem::Skill(Skill { name, files }),
            );
        }
        let mut add = |origin: PathBuf, what| push(origin, Source::Own, what);
        let rules = root.join("RULES.md");
        let own = own_rules(&String::from_utf8(read(&rules).unwrap_or_default()).unwrap());
        if !own.is_empty() {
            add(rules, FoundItem::Instructions { text: own });
        }
        for (name, path) in below(&root.join("memory")) {
            let title = name.trim_end_matches(".md").to_owned();
            let text = fs::read_to_string(&path).unwrap();
            add(path, FoundItem::Fact { title, text });
        }
        for (name, path) in below(&root.join("themes")) {
            if !last.files.contains_key(&path) {
                let data = read(&path).unwrap();
                let name = format!("themes/{name}");
                add(path, FoundItem::File { name, data });
            }
        }
        if let Some(data) = read(&root.join("tools.json"))
            && let Ok(tools) = serde_json::from_slice::<BTreeMap<String, Value>>(&data)
        {
            for (name, value) in tools {
                if !last.tools.contains(&name) {
                    let transport: Transport = serde_json::from_value(value).unwrap();
                    let tool = Tool { name, transport };
                    add(root.join("tools.json"), FoundItem::Tool(tool));
                }
            }
        }
        Ok(found)
    }

    fn find_in_project(&self, _: &Machine, project: &Path) -> Vec<Found> {
        let from = Source::Project(project.into());
        let rules = project.join("TESTY.md");
        let rules = fs::read_to_string(&rules).map(|text| Found {
            origin: rules,
            from: from.clone(),
            what: FoundItem::Instructions { text },
        });
        let skills = skills_in(&project.join(".testy/skills")).into_iter();
        let skills = skills.map(|(origin, skill)| Found {
            origin,
            from: from.clone(),
            what: FoundItem::Skill(skill),
        });
        rules.into_iter().chain(skills).collect()
    }
}

/// A chat is `chats/<session>.txt`. Its first line is the folder it was about, or empty. Then
/// each line is a message, in turns.
impl ChatReader for Testy {
    fn agent(&self) -> &'static str {
        AGENT
    }

    fn list(&self, machine: &Machine) -> Result<Vec<ChatRef>, AgentError> {
        let files = below(&root(machine).join("chats")).into_iter();
        let chats = files.map(|(name, path)| ChatRef {
            session: name.trim_end_matches(".txt").into(),
            stamp: fs::metadata(&path).unwrap().len().to_string(),
            path,
        });
        Ok(chats.collect())
    }

    fn read(&self, _: &Machine, chat: &ChatRef) -> Result<Chat, AgentError> {
        let text = fs::read_to_string(&chat.path).unwrap();
        if text == "damaged" {
            return Err(AgentError::Unknown {
                path: chat.path.clone(),
                why: "it is damaged".into(),
            });
        }
        let mut lines = text.lines();
        let folder = lines.next().filter(|l| !l.is_empty()).map(Into::into);
        let messages = lines.enumerate().map(|(n, line)| Message {
            role: if n % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            },
            text: line.into(),
            at: None,
            tool: None,
        });
        Ok(Chat {
            agent: AGENT.into(),
            session: chat.session.clone(),
            title: None,
            folder,
            started: Some("2026-12-01T10:00:00Z".into()),
            ended: None,
            messages: messages.collect(),
        })
    }
}
