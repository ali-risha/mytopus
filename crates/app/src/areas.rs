//! Areas: work, personal life and projects, and which agents may see them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mytopus_core::chats::Chats;
use mytopus_core::items::Who;
use mytopus_core::spaces::{ChatMode, PERSONAL, SpaceDraft};
use serde::{Deserialize, Serialize};

use crate::config::{Config, real_path};
use crate::error::{Answer, ApiError, Code};
use crate::items::{NewId, all_items};
use crate::show::kind_name;
use crate::{Brain, Inner};

#[derive(Debug, Serialize)]
pub(crate) struct Areas {
    areas: Vec<Area>,
}

#[derive(Debug, Serialize)]
struct Area {
    id: String,
    title: String,
    all_agents: bool,
    agents: BTreeSet<String>,
    chats: ChatMode,
    folders: Vec<String>,
    counts: BTreeMap<&'static str, usize>,
    built_in: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveRequest {
    #[serde(default)]
    id: Option<String>,
    title: String,
    #[serde(default)]
    project: bool,
    #[serde(default)]
    all_agents: Option<bool>,
    #[serde(default)]
    agents: Option<BTreeSet<String>>,
    #[serde(default)]
    chats: Option<ChatMode>,
    #[serde(default)]
    folders: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DeleteRequest {
    id: String,
    #[serde(default)]
    move_to: Option<String>,
}

/// Whether any area keeps chats.
pub(crate) fn keeps_chats(brain: &Brain) -> bool {
    let spaces = brain.store.spaces();
    spaces.values().any(|s| s.chats != ChatMode::Nothing)
}

/// Check the folders of an area. A folder can only belong to one of them.
fn read_folders(folders: &[String], id: Option<&str>, config: &Config) -> Answer<Vec<PathBuf>> {
    let mut result = Vec::new();
    for text in folders.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let path = PathBuf::from(text);
        if !path.is_absolute() {
            return Err(
                ApiError::invalid(format!("“{text}” is not the full path of a folder."))
                    .hint("Choose the folder on the screen, or copy its full path."),
            );
        }
        let path: PathBuf = path.components().collect();
        let real = real_path(&path).unwrap_or_else(|| path.clone());
        let owner = config.folders.iter().find(|(known, _)| {
            let known_real = config.real_folders.get(*known).unwrap_or(known);
            **known == path || *known_real == real
        });
        if let Some((_, owner)) = owner.filter(|(_, owner)| Some(owner.as_str()) != id) {
            return Err(ApiError::new(
                Code::Exists,
                format!("The folder “{text}” already belongs to the area “{owner}”."),
            )
            .hint("Remove it there first."));
        }
        result.push(path);
    }
    Ok(result)
}

impl Inner {
    pub(crate) fn areas_list(&self) -> Answer<Areas> {
        self.brain(|brain| {
            let mut counts: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
            for view in all_items(brain) {
                let area = counts.entry(view.body.space.clone()).or_default();
                *area.entry(kind_name(view.kind)).or_default() += 1;
            }
            let folders = |id: &str| {
                let own = brain.config.folders.iter().filter(|(_, area)| *area == id);
                own.map(|(path, _)| path.display().to_string()).collect()
            };
            let mut areas: Vec<Area> = brain
                .store
                .spaces()
                .into_values()
                .map(|space| Area {
                    all_agents: space.all_agents,
                    agents: space.agents,
                    chats: space.chats,
                    folders: folders(&space.id),
                    counts: counts.remove(&space.id).unwrap_or_default(),
                    built_in: space.id == PERSONAL,
                    title: space.title,
                    id: space.id,
                })
                .collect();
            areas.sort_by_key(|a| (!a.built_in, a.id.contains('/'), a.title.to_lowercase()));
            Ok(Areas { areas })
        })
    }

    pub(crate) fn areas_save(&self, request: SaveRequest) -> Answer<NewId> {
        let title = request.title.trim().to_owned();
        if title.is_empty() {
            return Err(ApiError::invalid("The area needs a name."));
        }
        let home = &self.places.home;
        let config = Config::load(home)?;
        let folders = request
            .folders
            .map(|f| read_folders(&f, request.id.as_deref(), &config))
            .transpose()?;
        let starts_keeping = request.chats.is_some_and(|mode| mode != ChatMode::Nothing)
            && !self.brain(|brain| Ok(keeps_chats(brain)))?;
        if starts_keeping {
            // Only chats from now on are saved by themselves. Older ones only when asked for.
            self.note_chats(None)?;
        }
        let id = self.change(|brain| {
            let draft = SpaceDraft {
                id: request.id,
                title,
                project: request.project,
                all_agents: request.all_agents,
                agents: request.agents,
                chats: request.chats,
            };
            Ok(brain.store.save_space(&Who::Person, draft)?)
        })?;
        if let Some(folders) = folders {
            Config::change(home, |config| config.set_folders(&id, folders))?;
        }
        self.signal.changed();
        Ok(NewId { id })
    }

    pub(crate) fn areas_delete(&self, request: DeleteRequest) -> Answer<()> {
        if request.id == PERSONAL {
            let message = "This area always exists. You can empty it, but not delete it.";
            return Err(ApiError::new(Code::NotAllowed, message));
        }
        let to = request.move_to.as_deref();
        self.change(|brain| {
            brain.store.delete_space(&Who::Person, &request.id, to)?;
            if let Some(to) = to {
                let chats = Chats::new(brain.store, brain.ring);
                let own = chats.list(&Who::Person)?.into_iter();
                let own: Vec<_> = own.filter(|c| c.area == request.id).map(|c| c.id).collect();
                if !own.is_empty() {
                    chats.move_to(&Who::Person, &own, to)?;
                }
            }
            Ok(())
        })?;
        Config::change(&self.places.home, |config| match to {
            // An agent in that folder should go on with the things that moved.
            Some(to) => {
                for area in config.folders.values_mut().filter(|a| **a == request.id) {
                    *area = to.to_owned();
                }
            }
            None => config.set_folders(&request.id, Vec::new()),
        })?;
        Ok(())
    }
}

/// The area for work in a folder. Everything without one belongs to `personal`.
pub(crate) fn area_for(brain: &Brain, folder: Option<&Path>) -> String {
    let named = folder.and_then(|f| brain.config.area_of(f));
    let spaces = brain.store.spaces();
    named
        .filter(|id| spaces.contains_key(*id))
        .unwrap_or(PERSONAL)
        .to_owned()
}
