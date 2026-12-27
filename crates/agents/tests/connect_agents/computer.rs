//! A made-up computer in a temporary folder, and the steps of the app: plan, write, remember.
//! No test ever comes near the real files of an agent.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use mytopus_agents::connectors::{apply, by_id, custom};
use mytopus_agents::{
    AgentError, Connector, Found, FoundItem, Machine, Os, Plan, Record, Setting, Skill, Source,
    Tool, Transport, Wanted,
};
use mytopus_core::guard::clean;
use tempfile::TempDir;

/// Files by their name in the home folder.
pub type Files<'a> = [(&'a str, &'a str)];
/// Every file with its content, and every folder with `None`.
pub type Tree = BTreeMap<String, Option<Vec<u8>>>;

pub struct Computer {
    folder: TempDir,
    pub machine: Machine,
    /// The records of the connected agents, as text, because the app keeps them in files.
    records: BTreeMap<String, String>,
}

impl Computer {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("Zoë 语");
        fs::create_dir(&home).unwrap();
        // On a Mac, the folder for temporary files is behind a link.
        let home = match cfg!(unix) {
            true => fs::canonicalize(&home).unwrap(),
            false => home,
        };
        let machine = Machine {
            os: if cfg!(windows) {
                Os::Windows
            } else {
                Os::Linux
            },
            home,
            vars: BTreeMap::new(),
        };
        Self {
            folder,
            machine,
            records: BTreeMap::new(),
        }
    }

    pub fn with(files: &Files) -> Self {
        let computer = Self::new();
        for (name, text) in files {
            computer.write(name, text);
        }
        computer
    }

    /// A file in the home folder.
    pub fn path(&self, name: &str) -> PathBuf {
        let home = self.machine.home.clone();
        name.split('/').fold(home, |path, part| path.join(part))
    }

    /// A place outside of the home folder.
    pub fn outside(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn write(&self, name: &str, data: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    pub fn read(&self, name: &str) -> String {
        let data = fs::read(self.path(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        String::from_utf8(data).unwrap()
    }

    pub fn has(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    /// The person changes a file by hand.
    pub fn edit(&self, name: &str, old: &str, new: &str) {
        self.write(name, replaced(&self.read(name), old, new));
    }

    pub fn tree(&self) -> Tree {
        fn walk(folder: &Path, name: &str, tree: &mut Tree) {
            for entry in fs::read_dir(folder).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{name}{}", entry.file_name().to_str().unwrap());
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), tree);
                    tree.insert(name, None);
                } else {
                    tree.insert(name, Some(fs::read(entry.path()).unwrap()));
                }
            }
        }
        let mut tree = Tree::new();
        walk(&self.machine.home, "", &mut tree);
        tree
    }

    pub fn record(&self, id: &str) -> Record {
        let text = self.records.get(id);
        let record = text.map(|text| serde_json::from_str(text).unwrap());
        record.unwrap_or_default()
    }

    /// The app lost what it knows about an agent.
    pub fn forget(&mut self, id: &str) {
        self.records.remove(id);
    }

    /// An agent, or the one that Mytopus does not know.
    pub fn agent(&self, id: &str) -> Box<dyn Connector> {
        match id {
            CUSTOM => custom(id, "Otter", self.path("my otter")),
            _ => agent(id),
        }
    }

    pub fn plan(&self, id: &str, wanted: &Wanted) -> Result<Plan, AgentError> {
        self.agent(id).plan(&self.machine, wanted, &self.record(id))
    }

    /// Connects an agent or brings it up to date. Returns the notes for the person.
    pub fn connect(&mut self, id: &str, wanted: &Wanted) -> Vec<String> {
        let plan = self.plan(id, wanted).unwrap();
        self.carry_out(id, &plan);
        let again = self.plan(id, wanted).unwrap();
        assert_eq!(names(&again), [""; 0], "{id} changes something again");
        assert_eq!(again.record, plan.record, "{id}");
        plan.notes
    }

    pub fn plan_removal(&self, id: &str) -> Result<Plan, AgentError> {
        self.agent(id).plan_removal(&self.machine, &self.record(id))
    }

    /// Takes an agent off again. Returns the notes for the person.
    pub fn disconnect(&mut self, id: &str) -> Vec<String> {
        let plan = self.plan_removal(id).unwrap();
        self.carry_out(id, &plan);
        assert_eq!(plan.record, Record::default(), "{id}");
        self.forget(id);
        let again = self.plan_removal(id).unwrap();
        assert_eq!(names(&again), [""; 0], "{id} changes something again");
        plan.notes
    }

    fn carry_out(&mut self, id: &str, plan: &Plan) {
        let reasons = plan.changes.iter().map(|change| &change.why);
        for text in plan.notes.iter().chain(reasons) {
            check_words(text);
        }
        apply(plan, &self.outside("backups").join(id)).unwrap();
        let record = serde_json::to_string(&plan.record).unwrap();
        self.records.insert(id.to_owned(), record);
    }

    pub fn find(&self, id: &str) -> Vec<Found> {
        self.agent(id)
            .find(&self.machine, &self.record(id))
            .unwrap()
    }

    /// What `find` returns, in short lines that are easy to compare.
    pub fn found(&self, id: &str) -> Vec<String> {
        self.find(id).iter().map(show).collect()
    }

    /// The same, with whose it is.
    pub fn sources(&self, id: &str) -> Vec<String> {
        self.find(id).iter().map(with_source).collect()
    }

    /// What the app wants for an agent after the person brought everything in that it knows. The
    /// brain cleans the texts, and keeps tools as text and the other files of a skill as they are.
    fn brought_in(&self, id: &str) -> Wanted {
        let kept = |data: Vec<u8>| match String::from_utf8(data) {
            Ok(text) => clean(&text).into_bytes(),
            Err(error) => error.into_bytes(),
        };
        let mut wanted = nothing();
        for found in self.find(id) {
            match found.what {
                FoundItem::Skill(mut skill) => {
                    let text = skill.files.get_mut("SKILL.md").unwrap();
                    *text = kept(std::mem::take(text));
                    wanted.skills.push(skill);
                }
                FoundItem::Tool(tool) => {
                    let text = serde_json::to_string(&tool).unwrap();
                    wanted.tools.push(serde_json::from_str(&text).unwrap());
                }
                FoundItem::File { name, data } => {
                    wanted.files.insert(name, kept(data));
                }
                // The app leaves out what the agent already reads by itself.
                FoundItem::Instructions { .. } | FoundItem::Fact { .. } => {}
            }
        }
        wanted
    }
}

/// The id of an agent in the folder `my otter`, which Mytopus does not know.
pub const CUSTOM: &str = "my-otter";

fn show(found: &Found) -> String {
    match &found.what {
        FoundItem::Fact { title, text } => format!("fact {title}: {text}"),
        FoundItem::Instructions { text } => format!("instructions {text}"),
        FoundItem::Skill(skill) => {
            let files: Vec<&str> = skill.files.keys().map(String::as_str).collect();
            format!("skill {}: {}", skill.name, files.join(", "))
        }
        FoundItem::Tool(tool) => serde_json::to_string(tool).unwrap(),
        FoundItem::File { name, .. } => format!("file {name}"),
    }
}

/// One thing that was found, in a short line that starts with whose it is.
pub fn with_source(found: &Found) -> String {
    let source = match &found.from {
        Source::Own => "own".to_owned(),
        Source::Account => "account".to_owned(),
        Source::Plugin(name) => format!("plugin {name}"),
        Source::Command => "command".to_owned(),
        Source::Project(_) => "project".to_owned(),
    };
    format!("{source}: {}", show(found))
}

pub fn agent(id: &str) -> Box<dyn Connector> {
    by_id(id).unwrap()
}

/// The names of the files that a plan changes.
pub fn names(plan: &Plan) -> Vec<String> {
    let name = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
    let changes = plan.changes.iter();
    changes.map(|change| name(&change.path)).collect()
}

/// What people read must be understandable without technical knowledge.
pub fn check_words(text: &str) {
    const HARD: [&str; 16] = [
        "MCP",
        "hook",
        "JSON",
        "TOML",
        "YAML",
        "UTF",
        "SHA",
        "config",
        "vault",
        "token",
        "server",
        "repository",
        "path ",
        "directory",
        "symlink",
        "parse",
    ];
    for word in HARD {
        // The names of files, and names in quotes, are what they are.
        let is_name = |word: &&str| word.contains(['/', '\\', '.', '"']);
        let words: Vec<&str> = text.split(' ').filter(|word| !is_name(word)).collect();
        assert!(!words.join(" ").contains(word), "{word}: {text}");
    }
}

/// Without an old text, the new one goes to the end.
#[track_caller]
pub fn replaced(text: &str, old: &str, new: &str) -> String {
    if old.is_empty() {
        return [text, new].concat();
    }
    assert_eq!(text.matches(old).count(), 1, "{old:?} in:\n{text}");
    text.replace(old, new)
}

/// A link to a folder that works without special rights on every system.
pub fn link_folder(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let done = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(done.status.success());
    }
}

/// A link to a file. Windows only lets administrators and developers make one, so it returns
/// whether that worked.
pub fn link_file(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let result = std::os::windows::fs::symlink_file(target, link);
    result.is_ok()
}

/// The Mytopus program. The folder does not exist, because nothing in these tests starts it.
pub fn program() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\Mytopus\mytopus.exe"
    } else {
        "/opt/mytopus/mytopus"
    })
}

/// Fills in the program as it stands between quotes in a settings file.
pub fn filled(text: &str) -> String {
    let program = program().to_str().unwrap().replace('\\', r"\\");
    text.replace("PROGRAM", &program)
}

pub fn skill(name: &str, text: &str) -> Skill {
    let top = format!("---\nname: {name}\ndescription: About {name}\n---\n\n{text}\n");
    Skill {
        name: name.to_owned(),
        files: BTreeMap::from([
            ("SKILL.md".to_owned(), top.into_bytes()),
            ("scripts/run it.py".to_owned(), b"print('hi')\n".to_vec()),
        ]),
    }
}

/// A brain with nothing in it.
pub fn nothing() -> Wanted {
    Wanted {
        program: program(),
        ..Wanted::default()
    }
}

pub fn wanted() -> Wanted {
    let web = |name: &str, header: &str, value: Setting| Tool {
        name: name.into(),
        transport: Transport::Http {
            url: format!("https://{name}.example/mcp"),
            headers: BTreeMap::from([(header.to_owned(), value)]),
        },
    };
    let units = Setting::Plain("metric".into());
    Wanted {
        text: "## About me\n\n- Likes short answers\n- Grüße, 你好\n".to_owned(),
        skills: vec![skill("tea-time", "Make tea.")],
        tools: vec![
            Tool {
                name: "weather".into(),
                transport: Transport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "@example/weather".into()],
                    env: BTreeMap::from([("UNITS".to_owned(), units)]),
                },
            },
            web("maps", "Accept-Language", Setting::Plain("de".into())),
            // Only our own program can use this one, because it needs a login.
            web(
                "notes",
                "Authorization",
                Setting::Secret("notes/Authorization".into()),
            ),
        ],
        hooks: true,
        ..nothing()
    }
}

/// The text from [`wanted`] as it stands in a file.
pub const PART: &str = "<!-- mytopus:start (Mytopus keeps this part up to date. Changes in here \
                        are replaced, changes outside stay.) -->\n## About me\n\n- Likes short \
                        answers\n- Grüße, 你好\n<!-- mytopus:end -->";

/// The brain some time later: other text, a changed skill and a new one, a tool less, one changed.
pub fn wanted_later() -> Wanted {
    let mut wanted = wanted();
    wanted.text = "## About me\n\n- Moved to Porto".to_owned();
    let mut changed = skill("tea-time", "Make tea, but green.");
    changed.files.remove("scripts/run it.py");
    changed.files.insert("cups.md".into(), b"Two.".to_vec());
    wanted.skills = vec![changed, skill("coffee", "Make coffee.")];
    wanted.tools.pop();
    wanted.tools[0].transport = Transport::Stdio {
        command: "uvx".into(),
        args: vec!["weather".into()],
        env: BTreeMap::new(),
    };
    wanted
}

/// The same text with the line ends of Windows.
pub fn windows(text: &str) -> String {
    text.replace('\n', "\r\n")
}

/// Connects an agent on the computer of somebody who already uses it, once with each kind of line
/// ends.
///
/// - `added` is what has to be new in the existing files, and behind which text: name, text, new.
/// - `new` are the files that have to be there afterwards. Those of the skill are always expected.
/// - `edits` are changes that the person makes after connecting: name, old text, new text. Without
///   an old text, the new one goes to the end of the file.
///
/// Nothing else may change, not even after bringing the agent up to date a few times. And after
/// disconnecting, every file must be as before, byte for byte, except for the person's own changes.
pub fn check_agent(
    id: &str,
    files: &Files,
    added: &[(&str, &str, &str)],
    new: &Files,
    edits: &[(&str, &str, &str)],
) {
    for line_ends in [str::to_owned, windows] {
        let mut computer = Computer::new();
        for (name, text) in files {
            computer.write(name, line_ends(text));
        }
        let before = computer.tree();
        assert_eq!(computer.connect(id, &wanted()), [""; 0]);

        let mut expected = before.clone();
        for (name, place, new) in added {
            let new = [*place, &filled(new)].concat();
            let text = text_of(&before, name);
            let text = replaced(&text, &line_ends(place), &line_ends(&new));
            expected.insert((*name).to_owned(), Some(text.into_bytes()));
        }
        let now = computer.tree();
        let is_skill = |name: &str| {
            name.contains("/skills") || name == ".agents" || name == ".agents/.mytopus.json"
        };
        for (name, data) in now.iter().filter(|(name, _)| is_skill(name)) {
            expected.insert(name.clone(), data.clone());
        }
        for (name, text) in new {
            expected.insert((*name).to_owned(), Some(filled(text).into_bytes()));
            for (at, _) in name.match_indices('/') {
                expected.entry(name[..at].to_owned()).or_insert(None);
            }
        }
        check_same(&now, &expected);

        for (name, old, new) in edits {
            computer.edit(name, &line_ends(old), &line_ends(new));
        }
        computer.connect(id, &wanted_later());
        computer.connect(id, &nothing());
        computer.connect(id, &wanted());
        assert_eq!(computer.disconnect(id), [""; 0]);
        let mut expected = before.clone();
        for (name, old, new) in edits {
            let text = text_of(&expected, name);
            let text = replaced(&text, &line_ends(old), &line_ends(new));
            expected.insert((*name).to_owned(), Some(text.into_bytes()));
        }
        check_same(&computer.tree(), &expected);
    }
}

/// The same for somebody who has not used the agent yet.
pub fn check_new(id: &str, new: &Files) {
    let mut computer = Computer::new();
    computer.connect(id, &wanted());
    for (name, text) in new {
        assert_eq!(computer.read(name), filled(text), "{name}");
    }
    computer.connect(id, &wanted_later());
    computer.connect(id, &wanted());
    computer.disconnect(id);
    check_same(&computer.tree(), &Tree::new());
}

/// Checks what `find` returns. When the agent is connected, that is still the same, because nothing
/// of ours belongs in it.
///
/// And if the person brings all of it in and connects the agent, it has everything already. So
/// nothing of it is written, and no note says that something is in the way.
#[track_caller]
pub fn check_found(mut computer: Computer, id: &str, expected: &[&str]) {
    let before = computer.tree();
    assert_eq!(computer.found(id), expected);
    computer.connect(id, &wanted());
    assert_eq!(computer.found(id), expected);
    computer.disconnect(id);
    check_same(&computer.tree(), &before);

    for line_ends in [str::to_owned, windows] {
        for (name, data) in &before {
            if data.is_some() {
                computer.write(name, line_ends(&text_of(&before, name)));
            }
        }
        let theirs = computer.tree();
        let brain = computer.brought_in(id);
        computer.connect(id, &nothing());
        let connected = computer.tree();
        assert_eq!(computer.connect(id, &brain), [""; 0], "{id}");
        check_same(&computer.tree(), &connected);
        computer.disconnect(id);
        check_same(&computer.tree(), &theirs);
    }
}

fn text_of(tree: &Tree, name: &str) -> String {
    String::from_utf8(tree[name].clone().unwrap()).unwrap()
}

#[track_caller]
pub fn check_same(now: &Tree, before: &Tree) {
    let names = |tree: &Tree| tree.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(now), names(before));
    for (name, data) in before {
        let text = |data: &Option<Vec<u8>>| {
            let data = data.as_ref();
            data.map(|data| String::from_utf8_lossy(data).into_owned())
        };
        let (now, before) = (text(&now[name]), text(data));
        assert!(now == before, "{name} is\n{now:?}\nand not\n{before:?}");
    }
}

/// A file that Mytopus can't read must stay as it is, and so must everything else.
pub fn check_refused(id: &str, name: &str, contents: &[&[u8]]) {
    for data in contents {
        let computer = Computer::new();
        computer.write(name, data);
        match computer.plan(id, &wanted()) {
            Err(AgentError::Unknown { path, why }) => {
                assert_eq!(path, computer.path(name));
                check_words(&why);
            }
            other => panic!("{id}, {name}, {data:?}: {other:?}"),
        }
    }
}

/// Made-up logins, put together here so that no scanner takes them for real ones.
pub fn login(number: usize) -> String {
    format!("ghp_{}", format!("a1B{number}").repeat(9))
}
