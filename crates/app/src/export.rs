//! Everything as normal files, and showing folders on the screen.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mytopus_agents::Os;
use mytopus_core::chat::{Message, Role};
use mytopus_core::chats::{ChatInfo, Chats};
use mytopus_core::files;
use mytopus_core::folder;
use mytopus_core::items::Who;
use mytopus_core::names::slug;
use mytopus_core::programs;
use mytopus_core::store::now_ms;
use serde::{Deserialize, Serialize};

use crate::Inner;
use crate::error::{Answer, ApiError, Code};
use crate::kit::day;
use crate::show::Show;

const README: &str = "\
# Your brain, as normal files

This is everything that Mytopus knew on the day of this export. The files are not encrypted, so
keep them in a safe place, and delete them when you don't need them any more.

- Each folder is an area. In it are facts, instructions, skills, tools, tasks and handoffs. In
  `agent-files` are things that only one agent understands, for example its commands and themes.
- `chats` has your saved chats.
";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExportRequest {
    path: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Exported {
    files: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpenRequest {
    what: String,
}

fn chat_text(show: &Show, info: &ChatInfo, messages: &[Message]) -> String {
    let agent = show.agent(&info.agent);
    let mut text = format!("# {}\n\n", info.title);
    let _ = writeln!(text, "- Agent: {agent}");
    let _ = writeln!(text, "- Computer: {}", show.computer(&info.computer));
    if let Some(folder) = &info.folder {
        let _ = writeln!(text, "- Folder: {folder}");
    }
    if let Some(started) = info.started {
        let _ = writeln!(text, "- Day: {}", day(started));
    }
    if info.only_summary {
        text.push_str("- Only the first request and the last answer were kept.\n");
    }
    for message in messages {
        let who = match (message.role, &message.tool) {
            (Role::User, _) => "You".to_owned(),
            (Role::Assistant, _) => agent.clone(),
            (Role::Tool, Some(tool)) => format!("Tool: {tool}"),
            (Role::Tool, None) => "Tool".to_owned(),
        };
        let _ = write!(text, "\n## {who}\n\n{}\n", message.text.trim());
    }
    text
}

/// A new folder in the one the person picked, so that nothing in there is replaced.
fn new_folder(parent: &Path) -> Answer<PathBuf> {
    let name = format!("Mytopus export {}", day(now_ms()));
    for n in 1..1000 {
        let path = parent.join(match n {
            1 => name.clone(),
            n => format!("{name} ({n})"),
        });
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(ApiError::file(&path, &e)),
        }
    }
    Err(ApiError::invalid(
        "There are too many exports in this folder.",
    ))
}

impl Inner {
    pub(crate) fn export(&self, request: ExportRequest) -> Answer<Exported> {
        let parent = PathBuf::from(request.path.trim());
        if !parent.is_absolute() {
            return Err(ApiError::invalid("This is not the full path of a folder."));
        }
        if !parent.is_dir() {
            return Err(ApiError::new(Code::NotFound, "This folder does not exist."));
        }
        if parent.starts_with(&self.places.brain) || parent.starts_with(&self.places.home) {
            return Err(ApiError::invalid(
                "Please choose a folder outside of the folders of Mytopus.",
            ));
        }
        let all: BTreeMap<String, Vec<u8>> = self.own_brain(|brain| {
            let mut all = folder::tree(brain.store);
            all.insert("README.md".into(), README.into());
            let chats = Chats::new(brain.store, brain.ring);
            let show = brain.show();
            let mut used = HashSet::new();
            for info in chats.list(&Who::Person)? {
                let (info, messages) = chats.read(&Who::Person, &info.id)?;
                let when = info.started.map_or_else(|| "no-date".into(), day);
                let stem = format!("chats/{when}-{}", slug(&info.title));
                let numbered = (2..).map(|n| format!("{stem}-{n}"));
                let name = [stem.clone()]
                    .into_iter()
                    .chain(numbered)
                    .find(|name| used.insert(name.clone()));
                if let Some(name) = name {
                    let text = chat_text(&show, &info, &messages);
                    all.insert(format!("{name}.md"), text.into_bytes());
                }
            }
            Ok(all)
        })?;
        let folder = new_folder(&parent)?;
        for (name, data) in &all {
            let path = name.split('/').fold(folder.clone(), |p, part| p.join(part));
            let written = path
                .parent()
                .map_or(Ok(()), files::private_dir)
                .and_then(|()| files::replace(&path, data));
            written.map_err(|e| ApiError::file(&path, &e))?;
        }
        Ok(Exported { files: all.len() })
    }

    pub(crate) fn open(&self, request: OpenRequest) -> Answer<()> {
        let folder = match request.what.as_str() {
            "brain_folder" => &self.places.brain,
            "data_folder" => &self.places.home,
            _ => return Err(ApiError::invalid("Mytopus can't open this.")),
        };
        if !folder.is_dir() {
            return Err(ApiError::new(
                Code::NotFound,
                "This folder does not exist yet.",
            ));
        }
        let program = match self.places.machine.os {
            Os::Windows => "explorer.exe",
            Os::Mac => "/usr/bin/open",
            Os::Linux => "xdg-open",
        };
        let started = programs::of_the_system(program).arg(folder).spawn();
        started.map(|_| ()).map_err(|_| {
            ApiError::new(Code::Internal, "The folder can't be shown.")
                .hint(format!("You find it here: {}", folder.display()))
        })
    }
}
