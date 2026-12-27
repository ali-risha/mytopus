//! The permission to use Mytopus without asking. Many agents ask the person before each use of a
//! tool. Some of them keep in a file which tools they need not ask about. Ours is one entry there,
//! and it only names Mytopus.
//!
//! This decides about questions to the person, so it is careful: what they have chosen themselves
//! always counts, and a file that looks different from what we know is left alone.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::draft::{Draft, Opened};
use super::edit::{Edit, Format, Settings, Step, What};
use super::tools::OWN;
use crate::{AgentError, Machine, Wanted};

/// Where and how an agent keeps what it may use without asking.
pub(crate) struct Permission {
    /// The file. Gets the agent's folder. `None` if the program that reads it is not there.
    pub file: fn(&Machine, &Path) -> Option<PathBuf>,
    pub format: Format,
    /// The way to the place in the file.
    pub place: &'static [&'static str],
    pub entry: Entry,
}

/// What stands at the place.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Entry {
    /// A list of all that is allowed. Ours is one of the items. Gets the name of our connection.
    Item(fn(&str) -> String),
    /// One value, in the settings of our own connection.
    Value(&'static str),
}

/// Our entry in the record. The tool connections can be in the same file, and none of ours has a
/// name with a space in it.
const KEY: &str = "use without asking";

/// Whether an entry in the record is the permission, and not a tool connection.
pub(crate) fn is_permission(name: &str) -> bool {
    name == KEY
}

impl Permission {
    fn path(&self) -> Vec<Step<'static>> {
        self.place.iter().map(|key| Step::Key(key)).collect()
    }

    fn goal(&self) -> String {
        match self.entry {
            Entry::Item(name) => name(OWN),
            Entry::Value(value) => value.to_owned(),
        }
    }

    /// The way to `entry`, if it is there.
    fn find(&self, settings: &Settings, entry: &Value) -> Edit<Option<Vec<Step<'static>>>> {
        let mut path = self.path();
        let Some(there) = settings.get(&path)? else {
            return Ok(None);
        };
        match (self.entry, &there.what) {
            (Entry::Item(_), What::List(items)) => {
                let index = items.iter().position(|item| item.value() == *entry);
                Ok(index.map(|index| {
                    path.push(Step::Item(index));
                    path
                }))
            }
            (Entry::Item(_), _) => Err("a list was expected, but something else is there".into()),
            (Entry::Value(_), _) => Ok((there.value() == *entry).then_some(path)),
        }
    }

    /// Whether the person has chosen something else at the place.
    fn is_taken(&self, settings: &Settings) -> Edit<bool> {
        let is_value = matches!(self.entry, Entry::Value(_));
        Ok(is_value && settings.get(&self.path())?.is_some())
    }

    fn add(&self, settings: &mut Settings, entry: &Value) -> Edit<()> {
        match self.entry {
            Entry::Item(_) => settings.push(&self.path(), entry),
            Entry::Value(_) => settings.set(&self.path(), entry),
        }
    }
}

/// What came out of a look at the file.
enum Outcome {
    /// Our entry is there.
    Ours,
    /// It is there or not, but it is not ours.
    NotOurs,
    /// The person took ours out, or wrote something else in its place.
    Undone,
    /// They had chosen something else before.
    Taken,
}

/// Adds the permission, or removes it if it is not wanted.
pub(crate) fn plan(draft: &mut Draft, wanted: Option<&Wanted>) -> Result<(), AgentError> {
    let agent = draft.agent;
    let Some(table) = &agent.permission else {
        return Ok(());
    };
    let Some(path) = (table.file)(draft.machine, &draft.folder) else {
        return Ok(());
    };
    let wanted = wanted.is_some_and(|wanted| wanted.unasked);
    let written = draft.last.entries.get(&path);
    let old = written.and_then(|written| written.get(KEY)).cloned();
    if !wanted && old.is_none() {
        return Ok(());
    }
    draft.allow(&path);
    let goal = table.goal();
    let data = match draft.open(&path, "the permission to use Mytopus without asking", &goal) {
        Ok(Opened::File(data)) => data,
        Ok(Opened::Link) => return Ok(()),
        Err(AgentError::Unknown { why, .. }) => {
            leave(draft, &path, &goal, &why, wanted);
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    // With a new file, nobody took anything out of it.
    let is_known = old.is_some() && path.exists();
    let settings = Settings::open(table.format, data.as_deref(), draft.created(&path));
    let done = settings.and_then(|mut settings| {
        let outcome = change(table, &mut settings, wanted, &goal, old.as_ref(), is_known)?;
        Ok((settings, outcome))
    });
    let (settings, outcome) = match done {
        Ok(done) => done,
        Err(why) => {
            leave(draft, &path, &goal, &why, wanted);
            return Ok(());
        }
    };
    match outcome {
        Outcome::Undone => draft.note(format!(
            "You changed in {name} that it can use Mytopus without asking, so Mytopus leaves it \
             like that. To allow it again, switch it off here, save, and switch it on again.",
            name = agent.name
        )),
        Outcome::Taken => draft.note(format!(
            "You already chose in {} when it asks about Mytopus. That stays as it is.",
            agent.name
        )),
        Outcome::Ours | Outcome::NotOurs => {}
    }
    let record = match outcome {
        Outcome::Ours => Some(Value::from(goal)),
        // Remembered, so that it does not come back by itself.
        Outcome::Undone => old,
        Outcome::NotOurs | Outcome::Taken => None,
    };
    let why = match wanted {
        true => format!("Lets {} use Mytopus without asking", agent.name),
        false => format!("Lets {} ask again before it uses Mytopus", agent.name),
    };
    let entry = record.map(|entry| (KEY.to_owned(), entry));
    draft.set_entries(&path, is_permission, entry);
    draft.save(&path, data, &settings, why);
    Ok(())
}

/// `old` is what we wrote the last time, and `is_known` whether the file is still the one from then.
fn change(
    table: &Permission,
    settings: &mut Settings,
    wanted: bool,
    goal: &str,
    old: Option<&Value>,
    is_known: bool,
) -> Edit<Outcome> {
    let goal = Value::from(goal);
    let there = match old {
        Some(old) => table.find(settings, old)?,
        None => None,
    };
    if !wanted {
        if let Some(there) = there {
            settings.remove(&there)?;
        }
        settings.tidy()?;
        return Ok(Outcome::NotOurs);
    }
    if let Some(there) = there {
        if old != Some(&goal) {
            settings.set(&there, &goal)?;
        }
        return Ok(Outcome::Ours);
    }
    if is_known {
        return Ok(Outcome::Undone);
    }
    // The person has the same entry already, so there is nothing to add.
    if table.find(settings, &goal)?.is_some() {
        return Ok(Outcome::NotOurs);
    }
    if table.is_taken(settings)? {
        return Ok(Outcome::Taken);
    }
    table.add(settings, &goal)?;
    Ok(Outcome::Ours)
}

/// Tells the person that the file stays as it is. What we know about it stays, too.
fn leave(draft: &mut Draft, path: &Path, goal: &str, why: &str, wanted: bool) {
    let (name, path) = (draft.agent.name, path.display());
    draft.note(match wanted {
        true => format!(
            "Mytopus could not add to {path} that {name} can use it without asking: {why}. The \
             file stays as it is."
        ),
        false => format!(
            "Mytopus could not change {path}: {why}. If you want {name} to ask before it uses \
             Mytopus, please delete \"{goal}\" there yourself."
        ),
    });
}
