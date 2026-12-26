//! A plan while it is being made. It also keeps the record of what is ours up to date.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agent::Agent;
use super::edit::{Format, Settings, settings};
use super::files::{self, unknown};
use super::shared::Shared;
use crate::{AgentError, Change, Machine, Plan, Record};

pub(crate) struct Draft<'a> {
    pub agent: &'static Agent,
    pub machine: &'a Machine,
    /// What Mytopus wrote the last time.
    pub last: &'a Record,
    /// The agent's settings folder.
    pub folder: PathBuf,
    /// Whether everything of ours goes away.
    pub removing: bool,
    /// Starts as the last record, so that nothing is forgotten by accident.
    pub record: Record,
    /// The folder with skills for several agents, if this agent reads it.
    pub shared: Option<Shared>,
    plan: Plan,
}

/// A file that a layer wants to change.
pub(crate) enum Opened {
    /// Its content, or `None` if there is no such file.
    File(Option<Vec<u8>>),
    /// The file is behind a link, so it stays as it is.
    Link,
}

impl<'a> Draft<'a> {
    pub fn new(
        agent: &'static Agent,
        machine: &'a Machine,
        last: &'a Record,
        removing: bool,
    ) -> Self {
        let folder = (agent.folder)(machine);
        Self {
            agent,
            machine,
            last,
            removing,
            record: last.clone(),
            shared: None,
            plan: Plan {
                places: vec![folder.clone()],
                ..Plan::default()
            },
            folder,
        }
    }

    /// Allows changes to one more file or folder of the agent.
    pub fn allow(&mut self, place: &Path) {
        if !self.plan.places.iter().any(|known| known == place) {
            self.plan.places.push(place.to_owned());
        }
    }

    pub fn note(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.plan.notes.contains(&text) {
            self.plan.notes.push(text);
        }
    }

    /// Reads a file that may be changed later. Some agents keep everything in one settings file, so
    /// what another layer is going to write counts as already there.
    pub fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, AgentError> {
        files::guard(path, &self.plan.places)?;
        let mut changes = self.plan.changes.iter();
        match changes.find(|change| change.path == path) {
            Some(change) => Ok(change.after.clone()),
            None => files::read(path),
        }
    }

    /// Whether the way to a file leads through a link out of the agent's folder.
    pub fn leads_out(&self, path: &Path) -> bool {
        matches!(
            files::guard(path, &self.plan.places),
            Err(AgentError::Link(_))
        )
    }

    /// Reads a file of a layer that can be left out. `what` names the layer in a sentence, and
    /// `trace` is a piece of text that is only in the file if Mytopus put its part there.
    pub fn open(&mut self, path: &Path, what: &str, trace: &str) -> Result<Opened, AgentError> {
        match self.read(path) {
            Ok(data) => Ok(Opened::File(data)),
            Err(AgentError::Link(_)) => {
                let path_text = path.display();
                if !self.removing {
                    self.note(format!(
                        "{path_text} is a link to another place. Mytopus does not write through \
                         links, so it left out {what}."
                    ));
                } else if has_trace(path, trace) {
                    self.note(format!(
                        "{path_text} is a link to another place, so Mytopus did not change it. \
                         Please delete the part that Mytopus added there yourself."
                    ));
                }
                Ok(Opened::Link)
            }
            Err(error) => Err(error),
        }
    }

    /// Plans one change, unless the file already is as wanted. `before` is what [`Draft::read`]
    /// returned. Two changes of the same file become one.
    pub fn change(
        &mut self,
        path: &Path,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
        why: String,
    ) {
        if before == after {
            return;
        }
        let changes = &mut self.plan.changes;
        if let Some(first) = changes.iter_mut().find(|change| change.path == path) {
            first.after = after;
            first.why = format!("{}. {why}", first.why);
            changes.retain(|change| change.before != change.after);
            return;
        }
        changes.push(Change {
            path: path.to_owned(),
            before,
            after,
            why,
        });
    }

    /// The same for a file that holds only what Mytopus wrote.
    pub fn change_own(
        &mut self,
        path: &Path,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
        why: String,
    ) {
        if before.is_some() && before != after {
            self.plan.own.push(path.to_owned());
        }
        self.change(path, before, after, why);
    }

    /// Remembers the entries of one layer in a settings file. `is_its` tells the names that the
    /// layer uses, because another one can have entries in the same file.
    pub fn set_entries(
        &mut self,
        path: &Path,
        is_its: fn(&str) -> bool,
        ours: impl IntoIterator<Item = (String, Value)>,
    ) {
        let entries = self.record.entries.entry(path.to_owned()).or_default();
        entries.retain(|name, _| !is_its(name));
        entries.extend(ours);
        if entries.is_empty() {
            self.record.entries.remove(path);
        }
    }

    /// What Mytopus created in a file, besides its own entries.
    pub fn created(&self, path: &Path) -> &[String] {
        self.record.created.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn set_created(&mut self, path: &Path, names: Vec<String>) {
        if names.is_empty() {
            self.record.created.remove(path);
        } else {
            self.record.created.insert(path.to_owned(), names);
        }
    }

    pub fn settings(
        &self,
        format: Format,
        path: &Path,
        data: Option<&[u8]>,
    ) -> Result<Settings, AgentError> {
        Settings::open(format, data, self.created(path)).map_err(|why| unknown(path, why))
    }

    /// Plans to write a settings file back.
    pub fn save(&mut self, path: &Path, before: Option<Vec<u8>>, settings: &Settings, why: String) {
        let after = settings.finish();
        let created = match after {
            Some(_) => settings.created(),
            None => Vec::new(),
        };
        self.set_created(path, created);
        self.change(path, before, after, why);
    }

    /// Completes the plan: which folders are ours, and which of them nobody needs any more.
    pub fn finish(mut self) -> Result<Plan, AgentError> {
        let mut folders: BTreeSet<PathBuf> = self.last.folders.iter().cloned().collect();
        folders.extend(self.new_folders()?);
        let mut in_common = BTreeSet::new();
        if let Some(shared) = self.shared.take() {
            folders.extend(shared.folders().iter().cloned());
            let needed = folders.iter().filter(|folder| shared.needs(folder));
            in_common = needed.cloned().collect();
            let path = shared.path();
            let (before, after) = shared.finish(in_common.clone());
            let why = "Notes which skills in this folder come from Mytopus".to_owned();
            self.change_own(&path, before, after, why);
        }
        let made_by_us = |names: &Vec<String>| names.iter().any(|name| name == settings::FILE);
        let created = self.record.created.iter();
        let files: Vec<&PathBuf> = created
            .filter(|(_, names)| made_by_us(names))
            .map(|(path, _)| path)
            .chain(self.record.files.keys())
            .collect();
        let (needed, mut unused): (Vec<PathBuf>, Vec<PathBuf>) = folders
            .into_iter()
            .partition(|folder| files.iter().any(|file| file.starts_with(folder)));
        self.record.folders = needed;
        // Other agents still have skills in these.
        unused.retain(|folder| !in_common.contains(folder));
        self.plan.cleanup = unused;
        if !self.removing {
            self.plan.record = self.record;
        }
        // After a removal nothing is ours any more. What has to stay is in the notes.
        Ok(self.plan)
    }

    /// The folders that the changes so far are going to create.
    fn new_folders(&self) -> Result<BTreeSet<PathBuf>, AgentError> {
        let mut new = BTreeSet::new();
        for change in &self.plan.changes {
            if change.after.is_none() || change.before.is_some() {
                continue;
            }
            for folder in change.path.ancestors().skip(1) {
                if files::look(folder)?.is_some() {
                    break;
                }
                new.insert(folder.to_owned());
            }
        }
        Ok(new)
    }
}

/// A name for a sentence. Names can come from anywhere, so a long one is cut, and characters that
/// could confuse the reader are left out.
pub(crate) fn shown(name: &str) -> String {
    const LONGEST: usize = 80;
    let mut letters = name.chars().filter(|letter| !letter.is_control());
    let mut text: String = letters.by_ref().take(LONGEST).collect();
    if letters.next().is_some() {
        text.push('…');
    }
    format!("\"{text}\"")
}

/// Whether `trace` is in the file behind a link. Only for telling the person about it.
fn has_trace(path: &Path, trace: &str) -> bool {
    let Ok(real) = fs::canonicalize(path) else {
        return false;
    };
    let data = files::read(&real).ok().flatten().unwrap_or_default();
    String::from_utf8_lossy(&data).contains(trace)
}
