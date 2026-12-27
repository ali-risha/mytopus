//! The Mytopus part in the file with the person's own instructions.

use std::path::{Path, PathBuf};

use super::draft::{Draft, Opened};
use super::edit::{decode, encode, markdown, settings};
use super::files::{self, unknown};
use crate::{AgentError, Machine};

/// What goes into the file, as part of a sentence.
const WHAT: &str = "your instructions and facts";

/// The file that an agent reads at the start of every chat.
pub(crate) struct Text {
    /// Names in the agent's folder. If there are several, the agent reads only the first one that
    /// is not empty. If all are missing, the last one is made.
    pub files: &'static [&'static str],
    /// The agent does not read further than this many bytes.
    pub largest: usize,
    /// A new file would replace something the agent has built in. Then our part only goes into a
    /// file that the person already uses, and otherwise the person gets this note.
    pub never_new: Option<&'static str>,
    /// Another agent's file that this agent reads only as long as its own file is missing. A new
    /// file would hide the instructions in there.
    pub instead: Option<fn(&Machine) -> PathBuf>,
    /// Nobody knows which of the files the agent reads. Then it is the first one that is there, and
    /// if all are missing, the first one is made.
    pub first: bool,
    /// More files with the person's instructions that the agent reads as well. Mytopus only looks
    /// at them. Gets the agent's folder.
    pub others: fn(&Machine, &Path) -> Vec<PathBuf>,
}

impl Text {
    /// A single file without anything special, to start from.
    pub const SIMPLE: Self = Self {
        files: &[],
        largest: super::edit::LARGEST_FILE,
        never_new: None,
        instead: None,
        first: false,
        others: |_, _| Vec::new(),
    };
}

/// One of the files, split into the person's text and ours.
struct Page {
    path: PathBuf,
    data: Option<Vec<u8>>,
    mark: bool,
    text: String,
    /// The person's own text.
    own: String,
}

impl Page {
    fn is_used(&self) -> bool {
        !self.own.trim().is_empty()
    }
}

/// Makes `wanted` the Mytopus part of the right file, and takes it out of all others.
pub(crate) fn plan(draft: &mut Draft, wanted: &str) -> Result<(), AgentError> {
    let Some(table) = &draft.agent.text else {
        return Ok(());
    };
    let mut wanted = wanted.trim();
    let mut pages: Vec<Page> = Vec::new();
    let mut links = Vec::new();
    for name in table.files {
        let path = draft.folder.join(name);
        if table.first && draft.leads_out(&path) {
            // Often a link to another one of these files.
            links.push(path);
            continue;
        }
        match draft.open(&path, WHAT, markdown::START)? {
            Opened::File(data) => pages.push(open(path, data)?),
            // The agent may read just this one. Our part in another file would be of no use.
            Opened::Link => wanted = "",
        }
    }
    if let Some(link) = links.first()
        && pages.iter().all(|page| page.data.is_none())
    {
        draft.open(link, WHAT, markdown::START)?;
        wanted = "";
    }
    let chosen = if table.first {
        pages.iter().position(|page| page.data.is_some())
    } else {
        let last = pages.len().saturating_sub(1);
        Some(pages.iter().position(Page::is_used).unwrap_or(last))
    };
    let chosen = chosen.unwrap_or(0);
    for (index, page) in pages.into_iter().enumerate() {
        let block = if index == chosen && !wanted.is_empty() {
            allowed(draft, table, &page, wanted)?
        } else {
            ""
        };
        write(draft, page, block)?;
    }
    Ok(())
}

fn open(path: PathBuf, data: Option<Vec<u8>>) -> Result<Page, AgentError> {
    let (mark, text) =
        decode(data.as_deref().unwrap_or_default()).map_err(|why| unknown(&path, why))?;
    let text = text.to_owned();
    let own = markdown::without(&text).map_err(|why| unknown(&path, why))?;
    Ok(Page {
        path,
        data,
        mark,
        text,
        own,
    })
}

/// Checks whether our part would do harm in this file. If so, the person learns why it is missing.
fn allowed<'a>(
    draft: &mut Draft,
    table: &Text,
    page: &Page,
    wanted: &'a str,
) -> Result<&'a str, AgentError> {
    let name = draft.agent.name;
    if !page.is_used() {
        if let Some(note) = table.never_new {
            draft.note(note);
            return Ok("");
        }
        let made_by_us = draft
            .created(&page.path)
            .iter()
            .any(|n| n == settings::FILE);
        if let Some(other) = table.instead.map(|other| other(draft.machine))
            && (page.data.is_none() || made_by_us)
            && fs_has_text(&other)
        {
            draft.note(format!(
                "{name} already uses the instructions in {}. A file of its own would hide them, so \
                 Mytopus did not add one. If you connect the agent that this file belongs to, \
                 {name} reads the Mytopus text there.",
                other.display()
            ));
            return Ok("");
        }
    }
    let new = markdown::set(&page.text, wanted).map_err(|why| unknown(&page.path, why))?;
    if new.len() > table.largest {
        draft.note(format!(
            "{} is so long that {name} would not read all of it. Mytopus left out its own part.",
            page.path.display()
        ));
        return Ok("");
    }
    Ok(wanted)
}

/// Whether the file says anything. It is only looked at, so it may be behind a link.
fn fs_has_text(path: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(path) else {
        return false;
    };
    let data = files::read(&real).ok().flatten().unwrap_or_default();
    data.iter().any(|byte| !byte.is_ascii_whitespace())
}

fn write(draft: &mut Draft, page: Page, block: &str) -> Result<(), AgentError> {
    let agent = draft.agent.name;
    let had_part = markdown::has_part(&page.text);
    let new = markdown::set(&page.text, block).map_err(|why| unknown(&page.path, why))?;
    let mut created = draft.created(&page.path).to_vec();
    if page.data.is_none() {
        created = vec![settings::FILE.to_owned()];
    }
    let after = if new.trim().is_empty() && !created.is_empty() {
        None
    } else {
        Some(encode(page.mark, &new))
    };
    if after.is_none() {
        created.clear();
    }
    draft.set_created(&page.path, created);
    let why = match (had_part, block.is_empty()) {
        (false, _) => format!("Adds your instructions and most useful facts to {agent}"),
        (true, false) => format!("Updates your instructions and facts in {agent}"),
        (true, true) => format!("Takes the Mytopus text out of {agent}"),
    };
    draft.change(&page.path, page.data, after, why);
    Ok(())
}
