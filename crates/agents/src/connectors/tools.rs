//! Tool connections: the one to Mytopus itself, and the ones the person shares between agents.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::draft::{Draft, shown};
use super::edit::{Edit, Format, Settings, Step, What};
use super::files::unknown;
use super::hooks::is_start_note;
use super::logins::read_tool;
use super::permission::is_permission;
use super::secrets::fill_in;
use crate::{AgentError, Machine, Setting, Tool, Transport, Wanted};

/// The name of our own connection in every agent.
pub(crate) const OWN: &str = "mytopus";

/// Where and how an agent keeps its tool connections.
pub(crate) struct Tools {
    /// The files that can hold them. Gets the agent's folder.
    pub files: fn(&Machine, &Path) -> Vec<PathBuf>,
    pub which: Which,
    pub format: Format,
    pub listing: Listing,
    /// How the agent describes a tool that is a program on this computer.
    pub local: fn(Local) -> Value,
    /// How it describes a tool on the web, if it can use one.
    pub web: Option<fn(Web) -> Value>,
    /// Names that the agent keeps for itself.
    pub reserved: &'static [&'static str],
    pub longest_name: usize,
}

/// Which of the files gets our entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    /// The agent reads all of them. One is enough: the one that is already in use.
    One,
    /// Which one the agent reads depends on how it was installed, so all that can be in use.
    All,
}

/// How the entries stand in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listing {
    /// By name, in a section such as `mcpServers`.
    Section(&'static str),
    /// The file is a list of additions, and each tool is a plugin in one of them (DeepSeek
    /// Harness).
    Additions,
}

/// A tool that is a program on this computer.
pub(crate) struct Local<'a> {
    pub name: &'a str,
    pub command: &'a str,
    pub args: &'a [String],
    pub env: Map<String, Value>,
}

/// A tool on the web.
pub(crate) struct Web<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub headers: Map<String, Value>,
}

/// The plugin of DeepSeek Harness that connects to a tool.
const PLUGIN: &str = "@deepseek-ai/dsh-mcp-client";

/// The place of one entry in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Named,
    Addition { item: usize, plugin: usize },
}

impl Listing {
    /// All entries of a file.
    pub fn entries(self, settings: &Settings) -> Edit<Vec<(String, Spot, Value)>> {
        match self {
            Listing::Section(section) => {
                let node = settings.get(&[Step::Key(section)])?;
                Ok(match node.map(|node| &node.what) {
                    Some(What::Map(pairs)) => pairs
                        .iter()
                        .map(|pair| (pair.name.clone(), Spot::Named, pair.value.value()))
                        .collect(),
                    _ => Vec::new(),
                })
            }
            Listing::Additions => Ok(additions(settings)),
        }
    }

    /// The way to the settings of an entry.
    fn path<'a>(self, name: &'a str, spot: Spot) -> Vec<Step<'a>> {
        match (self, spot) {
            (Listing::Section(section), _) => vec![Step::Key(section), Step::Key(name)],
            (Listing::Additions, Spot::Addition { item, plugin }) => vec![
                Step::Item(item),
                Step::Key("insert"),
                Step::Item(plugin),
                Step::Key("config"),
            ],
            (Listing::Additions, Spot::Named) => Vec::new(),
        }
    }

    fn add(self, settings: &mut Settings, name: &str, entry: &Value) -> Edit<()> {
        match self {
            Listing::Section(_) => settings.set(&self.path(name, Spot::Named), entry),
            Listing::Additions => {
                let id = match name {
                    OWN => OWN.to_owned(),
                    other => format!("{OWN}-tool-{other}"),
                };
                let addition = json!({"insert": [{"id": id, "name": PLUGIN, "config": entry}]});
                settings.push(&[], &addition)
            }
        }
    }

    fn remove(self, settings: &mut Settings, name: &str, spot: Spot) -> Edit<()> {
        let path = self.path(name, spot);
        let Spot::Addition { item, .. } = spot else {
            return settings.remove(&path);
        };
        // The whole addition goes, unless the person put something else into it.
        let alone = |path: &[Step]| -> Edit<bool> {
            Ok(settings
                .get(path)?
                .is_none_or(|node| node.parts().len() < 2))
        };
        let whole = [Step::Item(item)];
        if alone(&whole)? && alone(&[whole[0], Step::Key("insert")])? {
            return settings.remove(&whole);
        }
        settings.remove(path.get(..3).unwrap_or(&path))
    }
}

fn additions(settings: &Settings) -> Vec<(String, Spot, Value)> {
    let list = settings.root().map(|root| root.value());
    let list = list.as_ref().and_then(Value::as_array);
    let mut found = Vec::new();
    for (item, addition) in list.into_iter().flatten().enumerate() {
        let plugins = addition.get("insert").and_then(Value::as_array);
        for (plugin, entry) in plugins.into_iter().flatten().enumerate() {
            let config = entry.get("config");
            let name = config.and_then(|config| config.get("serverName")?.as_str());
            if let (Some(config), Some(name)) = (config, name)
                && entry.get("name").and_then(Value::as_str) == Some(PLUGIN)
            {
                let spot = Spot::Addition { item, plugin };
                found.push((name.to_owned(), spot, config.clone()));
            }
        }
    }
    found
}

/// Makes the tool connections as wanted, or removes ours if nothing is wanted.
pub(crate) fn plan(draft: &mut Draft, wanted: Option<&Wanted>) -> Result<(), AgentError> {
    let Some(table) = &draft.agent.tools else {
        return Ok(());
    };
    let files = (table.files)(draft.machine, &draft.folder);
    for path in &files {
        draft.allow(path);
    }
    let chosen = choose(draft, table, &files)?;
    let (tools, entries) = match wanted {
        Some(wanted) => (
            wanted.tools.as_slice(),
            entries(draft, table, wanted, &files)?,
        ),
        None => (&[][..], BTreeMap::new()),
    };
    let nothing = BTreeMap::new();
    for (index, path) in files.iter().enumerate() {
        let gets_them = chosen.contains(&index);
        let entries = if gets_them { &entries } else { &nothing };
        plan_file(draft, table, path, entries, tools)?;
    }
    let ours = draft.record.entries.iter();
    let ours = ours.filter(|(path, _)| files.contains(path));
    let names = ours.flat_map(|(_, names)| names.keys());
    let names: BTreeSet<String> = names.filter(|name| is_tool(name)).cloned().collect();
    draft.record.tools = names.into_iter().collect();
    Ok(())
}

/// Whether an entry in the record is a tool connection. The start note and the permission can be in
/// the same file.
fn is_tool(name: &str) -> bool {
    !is_start_note(name) && !is_permission(name)
}

/// The files that get our entries, by their position.
fn choose(draft: &Draft, table: &Tools, files: &[PathBuf]) -> Result<Vec<usize>, AgentError> {
    let is_used = |path: &&PathBuf| match table.which {
        Which::One => path.exists(),
        Which::All => path.parent().is_some_and(Path::exists),
    };
    let used = files.iter().enumerate().filter(|(_, path)| is_used(path));
    let used: Vec<(usize, &PathBuf)> = used.collect();
    if table.which == Which::All && !used.is_empty() {
        return Ok(used.into_iter().map(|(index, _)| index).collect());
    }
    if used.len() > 1 {
        // The one that already has our entries stays the one.
        for &(index, path) in &used {
            let data = draft.read(path)?;
            let settings = draft.settings(table.format, path, data.as_deref())?;
            let entries = table.listing.entries(&settings);
            let entries = entries.map_err(|why| unknown(path, why))?;
            if entries.iter().any(|(name, ..)| name == OWN) {
                return Ok(vec![index]);
            }
        }
    }
    Ok(vec![used.first().map_or(0, |(index, _)| *index)])
}

/// What should be in the file, by name. Leaves out what the agent can't use, with a note.
fn entries(
    draft: &mut Draft,
    table: &Tools,
    wanted: &Wanted,
    files: &[PathBuf],
) -> Result<BTreeMap<String, Value>, AgentError> {
    let program = program_text(&wanted.program)?;
    let agent = draft.agent;
    let own = local_entry(table, OWN, program, &own_args(agent.id));
    let mut entries = BTreeMap::from([(OWN.to_owned(), own)]);
    let mut existing = None;
    for tool in &wanted.tools {
        let name = &tool.name;
        let problem = if table.reserved.contains(&name.as_str()) {
            format!("{} uses this name for something else", agent.name)
        } else if looks_like_us(name) {
            format!("names that start with \"{OWN}_\" are only for Mytopus itself")
        } else if !is_plain_name(name) || name.len() > table.longest_name {
            let existing = existing.get_or_insert_with(|| existing_entries(draft, table, files));
            if existing.iter().any(|(name, now)| is_same(tool, name, now)) {
                // The person connected it to this agent by hand, and the name works there.
                continue;
            }
            format!(
                "{} may not be able to use this name. A short one with just the letters a to z, \
                 digits and dashes works everywhere",
                agent.name
            )
        } else if entries.contains_key(name) {
            "there is already one with this name".to_owned()
        } else {
            entries.insert(name.clone(), entry(table, agent.id, program, tool));
            continue;
        };
        let name = shown(name);
        draft.note(format!(
            "The tool connection {name} was left out, because {problem}."
        ));
    }
    Ok(entries)
}

/// Everything in the files of an agent that can be read. If one can't, `plan_file` says why.
fn existing_entries(draft: &Draft, table: &Tools, files: &[PathBuf]) -> Vec<(String, Value)> {
    let read = |path: &PathBuf| {
        let data = draft.read(path).ok()?;
        let settings = draft.settings(table.format, path, data.as_deref()).ok()?;
        table.listing.entries(&settings).ok()
    };
    let entries = files.iter().filter_map(read).flatten();
    entries.map(|(name, _, entry)| (name, entry)).collect()
}

/// Whether an entry of the person is this tool. It can look different from ours, for example with
/// the login itself in it.
fn is_same(tool: &Tool, name: &str, entry: &Value) -> bool {
    // What a login is called does not matter.
    let filled = |tool: &Tool| fill_in(tool, |_| Some("login".to_owned())).ok();
    tool.name == name && read_tool(name, entry).is_some_and(|own| filled(&own) == filled(tool))
}

/// The path of our program as text, because settings files hold nothing but text.
pub(crate) fn program_text(program: &Path) -> Result<&str, AgentError> {
    program
        .to_str()
        .filter(|_| program.is_absolute())
        .ok_or_else(|| {
            unknown(
                program,
                "the place of the Mytopus program can't be written down",
            )
        })
}

fn own_args(agent: &str) -> [String; 3] {
    ["mcp", "--agent", agent].map(str::to_owned)
}

/// Names the agent too, because two areas of a brain can have a tool with the same name.
fn helper_args(agent: &str, tool: &str) -> [String; 4] {
    ["run-tool", "--agent", agent, tool].map(str::to_owned)
}

/// Agents put the names of a connection and of its tools together, as in `mcp__mytopus__recall`. So
/// a permission for everything of `mytopus` would also count for a connection like `mytopus__x`.
fn looks_like_us(name: &str) -> bool {
    let name = format!("{}__", name.to_ascii_lowercase());
    name.starts_with(&format!("{OWN}__")) && name.len() > OWN.len() + 2
}

/// Names that work in every agent: the documentation of most allows just these characters. A dash
/// in front would make an option out of the name when Mytopus starts the tool.
fn is_plain_name(name: &str) -> bool {
    let good = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    !name.is_empty() && !name.starts_with('-') && name.bytes().all(good)
}

/// Mytopus itself starts every tool that can't be written as it is.
fn entry(table: &Tools, agent: &str, program: &str, tool: &Tool) -> Value {
    direct_entry(table, tool)
        .unwrap_or_else(|| local_entry(table, &tool.name, program, &helper_args(agent, &tool.name)))
}

fn direct_entry(table: &Tools, tool: &Tool) -> Option<Value> {
    if !is_direct(tool) {
        return None;
    }
    let name = tool.name.as_str();
    let entry = compact(match &tool.transport {
        Transport::Stdio { command, args, env } => (table.local)(Local {
            name,
            command,
            args,
            env: plain_settings(env),
        }),
        Transport::Http { url, headers } => (table.web?)(Web {
            name,
            url,
            headers: plain_settings(headers),
        }),
    });
    // Somebody may have typed a login into a shared tool by hand. Reading the entry like one of the
    // person puts a label in its place, and then it is not the same tool any more.
    (read_tool(name, &entry).as_ref() == Some(tool)).then_some(entry)
}

fn local_entry(table: &Tools, name: &str, command: &str, args: &[String]) -> Value {
    compact((table.local)(Local {
        name,
        command,
        args,
        env: Map::new(),
    }))
}

/// Leaves out empty sections, which say nothing.
fn compact(mut entry: Value) -> Value {
    if let Some(fields) = entry.as_object_mut() {
        fields.retain(|_, value| !value.as_object().is_some_and(Map::is_empty));
    }
    entry
}

/// Whether a tool can be written as it is. Not if it needs a login, because no login may land in
/// an agent's file. And not if a text has signs in it that agents replace with something else.
fn is_direct(tool: &Tool) -> bool {
    let plain = |text: &str| !text.contains(['$', '{', '%']);
    let all_plain = |settings: &BTreeMap<String, Setting>| {
        settings.values().all(|setting| match setting {
            Setting::Plain(text) => plain(text),
            Setting::Secret(_) => false,
        })
    };
    match &tool.transport {
        Transport::Stdio { command, args, env } => {
            plain(command) && args.iter().all(|arg| plain(arg)) && all_plain(env)
        }
        Transport::Http { url, headers } => plain(url) && all_plain(headers),
    }
}

fn plain_settings(settings: &BTreeMap<String, Setting>) -> Map<String, Value> {
    settings
        .iter()
        .filter_map(|(name, setting)| match setting {
            Setting::Plain(text) => Some((name.clone(), text.clone().into())),
            Setting::Secret(_) => None,
        })
        .collect()
}

/// `wanted` are the entries for this file, and `tools` is what the brain knows about them.
fn plan_file(
    draft: &mut Draft,
    table: &Tools,
    path: &Path,
    wanted: &BTreeMap<String, Value>,
    tools: &[Tool],
) -> Result<(), AgentError> {
    let agent = draft.agent.name;
    let data = match draft.read(path) {
        Err(AgentError::Link(_)) if wanted.is_empty() => {
            if draft.removing {
                // Tells the person what is left to do.
                draft.open(path, "the tool connections", OWN)?;
            }
            return Ok(());
        }
        other => other?,
    };
    let mut written = draft.last.entries.get(path).cloned().unwrap_or_default();
    written.retain(|name, _| is_tool(name));
    let mut ours = BTreeMap::new();
    let refuse = |why: String| unknown(path, why);
    let mut settings = draft.settings(table.format, path, data.as_deref())?;
    // An entry that starts Mytopus for this agent is ours, also if the record of it got lost.
    let starts_us = |name: &str, entry: &Value| starts_us(entry, draft.agent.id, name);
    let entries = table.listing.entries(&settings).map_err(refuse)?;
    let entries = entries.into_iter();
    let strays = entries.filter(|(name, _, entry)| starts_us(name, entry));
    let mut names: BTreeSet<String> = strays.map(|(name, ..)| name).collect();
    names.extend(wanted.keys().chain(written.keys()).cloned());
    for name in &names {
        let mut same = table.listing.entries(&settings).map_err(refuse)?;
        same.retain(|(other, ..)| other == name);
        if same.len() > 1 {
            let name = shown(name);
            return Err(refuse(format!("the tool connection {name} is in it twice")));
        }
        let goal = wanted.get(name);
        let old = written.get(name);
        let Some((_, spot, now)) = same.pop() else {
            if let Some(goal) = goal {
                table
                    .listing
                    .add(&mut settings, name, goal)
                    .map_err(refuse)?;
                ours.insert(name.clone(), goal.clone());
            }
            continue;
        };
        let is_ours = old.map_or_else(|| starts_us(name, &now), |old| holds(&now, old));
        let is_there = |tool: &Tool| is_same(tool, name, &now);
        match goal {
            // Without Mytopus, one that starts it is of no use, whatever the person changed in it.
            None if is_ours || is_mytopus(&now) => table
                .listing
                .remove(&mut settings, name, spot)
                .map_err(refuse)?,
            None => draft.note(format!(
                "You changed the tool connection {} in {agent}, so it stays.",
                shown(name)
            )),
            Some(goal) if is_ours || old.is_some() && holds(&now, goal) => {
                let place = table.listing.path(name, spot);
                update(&mut settings, &place, old, goal).map_err(refuse)?;
                ours.insert(name.clone(), goal.clone());
            }
            Some(goal) => match old {
                Some(old) => {
                    draft.note(format!(
                        "You changed the tool connection {} in {agent}, so Mytopus leaves it as \
                         it is.",
                        shown(name)
                    ));
                    ours.insert(name.clone(), old.clone());
                }
                None if name == OWN => {
                    return Err(refuse(format!(
                        "it already has a tool connection named \"{OWN}\" that Mytopus did not \
                         add. Please rename or remove it first"
                    )));
                }
                // The person has the same connection already, so there is nothing to add.
                None if holds(&now, goal) || tools.iter().any(is_there) => {}
                None => draft.note(format!(
                    "{agent} already has a different tool connection named {}. It stays as it is.",
                    shown(name)
                )),
            },
        }
    }
    settings.tidy().map_err(refuse)?;
    if table.listing == Listing::Additions {
        // DeepSeek Harness does not start if this file is there without a list in it.
        settings.keep_list().map_err(refuse)?;
    }
    let why = match (written.contains_key(OWN), wanted.is_empty()) {
        (false, _) => format!("Adds the Mytopus tools to {agent}"),
        (true, false) => format!("Updates the tool connections in {agent}"),
        (true, true) => format!("Removes the Mytopus tools from {agent}"),
    };
    draft.set_entries(path, is_tool, ours);
    draft.save(path, data, &settings, why);
    Ok(())
}

/// Whether everything we wrote is still there and the same. Agents add things of their own to an
/// entry, for example which of its tools the person allowed. That is no reason to leave it alone.
pub(crate) fn holds(now: &Value, written: &Value) -> bool {
    match (now, written) {
        (Value::Object(now), Value::Object(written)) => written
            .iter()
            .all(|(key, old)| now.get(key).is_some_and(|now| holds(now, old))),
        _ => now == written,
    }
}

/// Changes only what is different, so that additions by the agent stay.
pub(crate) fn update(
    settings: &mut Settings,
    place: &[Step],
    old: Option<&Value>,
    new: &Value,
) -> Edit<()> {
    let Some(fields) = new.as_object() else {
        return settings.set(place, new);
    };
    for key in old
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(Map::keys)
    {
        if !fields.contains_key(key) {
            settings.remove(&[place, &[Step::Key(key)]].concat())?;
        }
    }
    for (key, value) in fields {
        settings.set(&[place, &[Step::Key(key)]].concat(), value)?;
    }
    Ok(())
}

/// Whether an entry starts Mytopus exactly as we write it for this agent.
fn starts_us(entry: &Value, agent: &str, name: &str) -> bool {
    arguments_for_us(entry).is_some_and(|args| match name {
        OWN => args == own_args(agent),
        _ => args == helper_args(agent, name),
    })
}

/// Whether an entry starts Mytopus, for whatever agent or tool.
pub(crate) fn is_mytopus(entry: &Value) -> bool {
    arguments_for_us(entry).is_some()
}

/// The arguments of an entry that starts Mytopus.
fn arguments_for_us(entry: &Value) -> Option<Vec<String>> {
    let (program, args) = command_of(entry);
    let program = program?;
    let name = program.rsplit(['/', '\\']).next()?;
    (name.strip_suffix(".exe").unwrap_or(name) == OWN).then_some(args)
}

/// The program and the arguments of an entry. Some agents keep both in one list.
pub(crate) fn command_of(entry: &Value) -> (Option<String>, Vec<String>) {
    let words = |value: Option<&Value>| -> Vec<String> {
        let list = value.and_then(Value::as_array).into_iter().flatten();
        list.filter_map(|word| Some(word.as_str()?.to_owned()))
            .collect()
    };
    match entry.get("command") {
        Some(Value::String(program)) => (Some(program.clone()), words(entry.get("args"))),
        list => {
            let mut words = words(list).into_iter();
            (words.next(), words.collect())
        }
    }
}
