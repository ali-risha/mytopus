//! What a connected agent gets: a text for its own instruction file, skills, tools and extras.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use mytopus_agents::{Limits, Skill, Tool, Wanted};
use mytopus_core::body::{Body, How};
use mytopus_core::items::{View, Who};
use mytopus_core::names::same_file_name;
use mytopus_core::op::Kind;
use mytopus_core::spaces::PERSONAL;
use mytopus_core::store::Store;

use crate::config::Options;
use crate::items::plain_words;
use crate::sync::Taken;

/// The name of the file that every skill has.
pub(crate) const SKILL_FILE: &str = "SKILL.md";
/// Fields of something that an agent had: whose it is (see [`Source`]), the name of the plugin or
/// of the project, and the agent.
///
/// [`Source`]: mytopus_agents::Source
pub(crate) const SOURCE: &str = "source";
pub(crate) const SOURCE_NAME: &str = "source_name";
pub(crate) const SOURCE_AGENT: &str = "source_agent";
/// Agents read this text in every chat, so it must not grow without end.
const MAX_BYTES: usize = 24_000;
/// Facts are short here. An agent can ask for the whole text.
const FACT_LETTERS: usize = 280;
const MAX_FACTS: usize = 40;

const START: &str = "\
# The person's shared memory (Mytopus)

The person uses several AI agents. Mytopus gives all of them the same memory, so that nobody has to explain things \
twice. You reach it with the tools of the MCP server `mytopus`:

- At the start of a chat, call `start` with the folder you work in. It tells you the rules, open tasks and the last \
handoff for this work.
- Look things up with `recall` before you ask the person something they may have told another agent already.
- Save with `remember` what will still matter in later chats: preferences, decisions, facts about the work. Never save \
passwords or keys.
- When work is left unfinished, or the person wants to go on with another agent, write a `handoff`.
";

/// What an agent should have, and what the person should know about it.
pub(crate) struct Brief {
    pub wanted: Wanted,
    pub notes: Vec<String>,
}

/// What this agent may see, the personal things first.
pub(crate) fn visible(store: &Store, agent: &str) -> Vec<View> {
    let who = Who::Agent {
        id: agent.into(),
        session: String::new(),
    };
    let mut views = store.views(&who);
    // Sorting keeps the order of things that are equal, and they come with the newest first.
    views.sort_by(|a, b| {
        let key = |v: &View| (v.body.space != PERSONAL, v.body.space.clone());
        key(a).cmp(&key(b))
    });
    views
}

/// `own_rules` are texts that the agent already has in its own files.
pub(crate) fn brief(
    store: &Store,
    agent: &str,
    options: Options,
    limits: Limits,
    own_rules: &[String],
    names: &dyn Fn(&str) -> String,
    program: PathBuf,
) -> Brief {
    let views = visible(store, agent);
    let mut notes = Vec::new();
    let text = if options.text {
        text(store, agent, &views, limits, own_rules, names)
    } else {
        String::new()
    };
    let skills = if options.skills {
        skills(store, agent, &views, &mut notes)
    } else {
        Vec::new()
    };
    let tools = if options.tools {
        tools(&views, &mut notes)
    } else {
        Vec::new()
    };
    let files = if options.extras {
        extras(store, &views, &mut notes)
    } else {
        BTreeMap::new()
    };
    Brief {
        wanted: Wanted {
            program,
            text,
            skills,
            tools,
            hooks: options.start_note,
            unasked: options.unasked,
            files,
            settled: BTreeMap::new(),
            instructions: BTreeMap::new(),
        },
        notes,
    }
}

/// Files of the person that may be brought up to date, see [`Wanted::settled`].
pub(crate) fn settled(
    store: &Store,
    taken: &Taken,
    agent: &str,
    options: Options,
) -> BTreeMap<PathBuf, String> {
    let views = visible(store, agent);
    let is_wanted = |view: &&View| match view.kind {
        Kind::Skill => options.skills,
        Kind::AgentFile => options.extras,
        _ => false,
    };
    let views = views.iter().filter(is_wanted);
    views.flat_map(|view| taken.settled(store, view)).collect()
}

/// A text that stops growing when it reaches the limits of the agent.
struct Text {
    text: String,
    bytes: usize,
    lines: usize,
}

impl Text {
    /// Add a part if there is room for it.
    fn add(&mut self, part: &str) -> bool {
        let lines = part.matches('\n').count();
        if part.len() > self.bytes || lines > self.lines {
            return false;
        }
        self.bytes -= part.len();
        self.lines -= lines;
        self.text.push_str(part);
        true
    }
}

fn text(
    store: &Store,
    agent: &str,
    views: &[View],
    limits: Limits,
    own_rules: &[String],
    names: &dyn Fn(&str) -> String,
) -> String {
    // Keep some room for the sentences at the end.
    const RESERVE: usize = 700;
    let mut out = Text {
        text: String::new(),
        bytes: limits.bytes.min(MAX_BYTES).saturating_sub(RESERVE),
        lines: limits.lines.saturating_sub(12),
    };
    if !out.add(START) {
        return String::new();
    }
    let own_rules: Vec<String> = own_rules.iter().map(|rule| plain_words(rule)).collect();
    let personal = |kind: Kind| {
        let fits = move |v: &&View| v.kind == kind && v.body.space == PERSONAL;
        views.iter().filter(fits)
    };

    let mut left_out = 0;
    let rules: Vec<&View> = personal(Kind::Instruction)
        .filter(|rule| {
            let words = plain_words(&rule.body.text);
            !own_rules.iter().any(|own| own.contains(&words))
        })
        .collect();
    let mut has_heading = false;
    for rule in rules {
        let heading = if has_heading {
            ""
        } else {
            "\n## Rules of the person\n"
        };
        let part = format!(
            "{heading}\n### {}\n\n{}\n",
            rule.body.name,
            rule.body.text.trim()
        );
        if out.add(&part) {
            has_heading = true;
        } else {
            left_out += 1;
        }
    }

    let mut has_heading = false;
    let facts: Vec<&View> = personal(Kind::Fact).collect();
    for fact in facts.iter().take(MAX_FACTS) {
        let heading = if has_heading { "" } else { FACTS_HEADING };
        let (line, source) = (fact_line(fact), source(fact, names));
        if !out.add(&format!("{heading}- {line}{source}\n")) {
            break;
        }
        has_heading = true;
    }

    let mut end = String::new();
    if left_out > 0 {
        let _ = write!(
            end,
            "\nThere was no room for {left_out} more rules. `start` shows them.\n"
        );
    }
    let spaces = store.spaces();
    let areas: Vec<&str> = spaces
        .values()
        .filter(|s| s.id != PERSONAL && s.open_to(agent))
        .map(|s| s.title.as_str())
        .take(20)
        .collect();
    if !areas.is_empty() {
        let list = areas.join(", ");
        let list = crate::show::short(&list, 300);
        let _ = write!(
            end,
            "\nThere are also areas with their own memory: {list}.\n"
        );
    }
    out.text.push_str(&end);
    out.text
}

/// Who wrote something, if it was not the person.
pub(crate) fn source(view: &View, names: &dyn Fn(&str) -> String) -> String {
    let by = &view.body.by;
    match (by.how, &by.agent) {
        (How::Agent, Some(agent)) => {
            format!(" (noted by {})", crate::show::short(&names(agent), 40))
        }
        _ => String::new(),
    }
}

/// A fact in one line. The title is often the beginning of the text.
pub(crate) const FACTS_HEADING: &str = "\n## Known facts\n\n";

pub(crate) fn fact_line(fact: &View) -> String {
    let text = crate::show::short(&fact.body.text, FACT_LETTERS);
    let name = fact.body.name.trim_end_matches('…');
    if text.starts_with(name) {
        text
    } else {
        crate::show::short(&format!("{name}: {text}"), FACT_LETTERS)
    }
}

/// Skills by name. If two areas have one with the same name, the first one counts.
fn skills(store: &Store, agent: &str, views: &[View], notes: &mut Vec<String>) -> Vec<Skill> {
    let mut list: Vec<Skill> = Vec::new();
    for view in views.iter().filter(|v| v.kind == Kind::Skill) {
        let body = &view.body;
        // The skills of a project only count there, and `start` names them. The agent that a
        // command was made for has it already.
        let is_own_command = body.field(SOURCE) == Some("command")
            && body.field(SOURCE_AGENT).is_some_and(|own| own == agent);
        if body.field(SOURCE) == Some("project") || is_own_command {
            continue;
        }
        if list.iter().any(|s| same_file_name(&s.name, &body.name)) {
            notes.push(format!(
                "There are two skills called “{}”. The one from “{}” was left out.",
                body.name, body.space
            ));
            continue;
        }
        let mut files = BTreeMap::from([(SKILL_FILE.to_owned(), body.text.clone().into_bytes())]);
        let mut is_complete = true;
        for (path, file) in &body.files {
            match store.file(file) {
                Some(data) => drop(files.insert(path.clone(), data)),
                None => is_complete = false,
            }
        }
        if is_complete {
            list.push(Skill {
                name: body.name.clone(),
                files,
            });
        } else {
            notes.push(format!(
                "Some files of the skill “{}” have not arrived on this computer yet.",
                body.name
            ));
        }
    }
    list
}

/// The tool connections of an agent.
pub(crate) fn tools_for(store: &Store, agent: &str) -> Vec<Tool> {
    tools(&visible(store, agent), &mut Vec::new())
}

fn tools(views: &[View], notes: &mut Vec<String>) -> Vec<Tool> {
    let mut list: Vec<Tool> = Vec::new();
    for view in views.iter().filter(|v| v.kind == Kind::Tool) {
        let body = &view.body;
        let Ok(mut tool) = serde_json::from_str::<Tool>(&body.text) else {
            notes.push(format!(
                "Mytopus does not understand the tool connection “{}”.",
                body.name
            ));
            continue;
        };
        tool.name.clone_from(&body.name);
        if list.iter().any(|t| same_file_name(&t.name, &tool.name)) {
            notes.push(format!(
                "There are two tool connections called “{}”. The one from “{}” was left out.",
                body.name, body.space
            ));
            continue;
        }
        list.push(tool);
    }
    list
}

/// Files that only this agent understands, by their path in its settings folder.
fn extras(store: &Store, views: &[View], notes: &mut Vec<String>) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for view in views.iter().filter(|v| v.kind == Kind::AgentFile) {
        let body = &view.body;
        if !seen.insert(body.name.to_lowercase()) {
            notes.push(format!(
                "There are two versions of {}. The one from “{}” was left out.",
                body.name, body.space
            ));
            continue;
        }
        if let Some(data) = extra_data(store, body) {
            files.insert(body.name.clone(), data);
        }
    }
    files
}

/// The content of such a file. It is only in `files` if it is not a text.
pub(crate) fn extra_data(store: &Store, body: &Body) -> Option<Vec<u8>> {
    match body.files.get("content") {
        Some(file) => store.file(file),
        None => Some(body.text.clone().into_bytes()),
    }
}
