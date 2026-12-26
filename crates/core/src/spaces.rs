//! Areas of the brain and which agents may see them.
//!
//! An area is a normal item, so its settings reach all computers. Only the person can change it.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::body::Body;
use crate::ids::ItemId;
use crate::items::{BrainError, Draft, Who};
use crate::names::slug;
use crate::op::Kind;
use crate::state::Contents;
use crate::store::Store;

/// The area that always exists.
pub const PERSONAL: &str = "personal";
const PROJECTS: &str = "projects/";

/// How much of the chats of an area is kept. Less comes first.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ChatMode {
    #[default]
    Nothing,
    Summaries,
    Full,
}

impl ChatMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Summaries => "summaries",
            Self::Full => "full",
        }
    }

    fn parse(text: Option<&str>) -> Self {
        match text {
            Some("full") => Self::Full,
            Some("summaries") => Self::Summaries,
            _ => Self::Nothing,
        }
    }
}

/// One area and its settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    /// `personal`, `work` or `projects/<name>`. Never changes, also when the title does.
    pub id: String,
    pub title: String,
    /// `None` while the built-in settings are used.
    pub item: Option<ItemId>,
    pub all_agents: bool,
    pub agents: BTreeSet<String>,
    pub chats: ChatMode,
}

impl Space {
    fn personal() -> Self {
        Self {
            id: PERSONAL.into(),
            title: "Personal".into(),
            item: None,
            all_agents: true,
            agents: BTreeSet::new(),
            chats: ChatMode::Nothing,
        }
    }

    pub fn open_to(&self, agent: &str) -> bool {
        self.all_agents || self.agents.contains(agent)
    }

    fn from_body(item: &ItemId, body: &Body) -> Option<Self> {
        is_space_id(&body.space).then(|| Self {
            id: body.space.clone(),
            title: body.name.clone(),
            item: Some(item.clone()),
            all_agents: body.field("all-agents") == Some("yes"),
            agents: body
                .fields
                .iter()
                .filter(|(_, value)| *value == "yes")
                .filter_map(|(name, _)| name.strip_prefix("agent:"))
                .map(str::to_owned)
                .collect(),
            chats: ChatMode::parse(body.field("chats")),
        })
    }

    /// Two versions of the same area exist. Until the person has decided, only what both allow
    /// is allowed.
    fn restrict(&mut self, other: &Self) {
        let both = |agent: &String| self.open_to(agent) && other.open_to(agent);
        let agents = self
            .agents
            .iter()
            .chain(&other.agents)
            .filter(|a| both(a))
            .cloned()
            .collect();
        self.agents = agents;
        self.all_agents &= other.all_agents;
        self.chats = self.chats.min(other.chats);
    }
}

/// Whether a text can be the id of an area: one name, or `projects/` and one name.
pub fn is_space_id(id: &str) -> bool {
    let name = id.strip_prefix(PROJECTS).unwrap_or(id);
    !name.is_empty() && slug(name) == name && id != "projects"
}

/// Settings of an area as the person wants them. `None` leaves a setting as it is.
#[derive(Debug, Clone, Default)]
pub struct SpaceDraft {
    /// `None` makes a new area.
    pub id: Option<String>,
    pub title: String,
    /// Make it an area for one project.
    pub project: bool,
    pub all_agents: Option<bool>,
    pub agents: Option<BTreeSet<String>>,
    pub chats: Option<ChatMode>,
}

impl Store {
    /// All areas that have settings, by id.
    pub fn spaces(&self) -> BTreeMap<String, Space> {
        let mut spaces: BTreeMap<String, Space> = BTreeMap::new();
        let items = self.state().items.values();
        for item in items.filter(|i| i.kind == Kind::Space) {
            let Some(current) = item.current(self) else {
                continue;
            };
            let mut bodies = vec![current.body];
            for op in &current.conflict {
                let digest = item.version(op).and_then(|v| v.body.as_ref());
                bodies.extend(digest.and_then(|d| self.body(d)));
            }
            for space in bodies.iter().filter_map(|b| Space::from_body(&item.id, b)) {
                match spaces.entry(space.id.clone()) {
                    Entry::Vacant(entry) => {
                        entry.insert(space);
                    }
                    Entry::Occupied(mut entry) => entry.get_mut().restrict(&space),
                }
            }
        }
        spaces
            .entry(PERSONAL.into())
            .or_insert_with(Space::personal);
        // What somebody who is contested has set does not count. But what it takes away stays away
        // until the person has decided.
        for (item, settings) in &self.state().disputed {
            for body in settings.iter().filter_map(|digest| self.body(digest)) {
                if let Some(other) = Space::from_body(item, &body)
                    && let Some(space) = spaces.get_mut(&other.id)
                {
                    space.restrict(&other);
                }
            }
        }
        spaces
    }

    /// Make an area or change its settings. Returns its id.
    pub fn save_space(&mut self, who: &Who, draft: SpaceDraft) -> Result<String, BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        let spaces = self.spaces();
        let (id, old) = match draft.id {
            Some(id) => {
                let old = spaces.get(&id).ok_or(BrainError::NoArea)?;
                (id, old.clone())
            }
            None => {
                let name = slug(&draft.title);
                let id = if draft.project {
                    format!("{PROJECTS}{name}")
                } else {
                    name
                };
                if !is_space_id(&id) {
                    return Err(BrainError::Invalid("Please choose another name.".into()));
                }
                if let Some(known) = spaces.get(&id) {
                    return Err(BrainError::Exists(known.item.clone()));
                }
                let new = Space {
                    id: id.clone(),
                    title: String::new(),
                    item: None,
                    all_agents: false,
                    agents: BTreeSet::new(),
                    chats: ChatMode::Nothing,
                };
                (id, new)
            }
        };
        let agents = draft.agents.unwrap_or_else(|| old.agents.clone());
        let mut fields: BTreeMap<String, Option<String>> = old
            .agents
            .iter()
            .map(|agent| (format!("agent:{agent}"), None))
            .collect();
        for agent in &agents {
            fields.insert(format!("agent:{agent}"), Some("yes".into()));
        }
        let all = draft.all_agents.unwrap_or(old.all_agents);
        fields.insert("all-agents".into(), all.then(|| "yes".into()));
        let chats = draft.chats.unwrap_or(old.chats);
        fields.insert("chats".into(), Some(chats.as_str().into()));
        self.save(
            who,
            Draft {
                item: old.item,
                fields,
                ..Draft::new(Kind::Space, &id, &draft.title, "")
            },
        )?;
        Ok(id)
    }

    /// Remove an area. Its items move to another area, or are deleted, which can be undone.
    pub fn delete_space(
        &mut self,
        who: &Who,
        id: &str,
        move_to: Option<&str>,
    ) -> Result<(), BrainError> {
        if *who != Who::Person {
            return Err(BrainError::PersonOnly);
        }
        if id == PERSONAL {
            return Err(BrainError::Invalid(
                "This area is always there and can't be removed.".into(),
            ));
        }
        let spaces = self.spaces();
        let space = spaces.get(id);
        if move_to.is_some_and(|to| to == id || !spaces.contains_key(to)) {
            return Err(BrainError::NoArea);
        }
        let items: Vec<ItemId> = self
            .views(who)
            .into_iter()
            .filter(|v| v.kind != Kind::Space && v.body.space == id)
            .map(|v| v.id)
            .collect();
        match move_to {
            Some(to) => self.move_items(who, &items, to)?,
            None => self.delete(who, &items)?,
        }
        match space.and_then(|s| s.item.clone()) {
            Some(item) => self.delete(who, &[item]),
            None => Ok(()),
        }
    }
}

/// Give read access to stored contents through a shared pointer.
pub(crate) fn body_of(store: &Store, digest: Option<&crate::ids::Digest>) -> Option<Arc<Body>> {
    store.body(digest?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        for good in ["personal", "work", "projects/my-site", "projects/مشروع"] {
            assert!(is_space_id(good), "{good}");
        }
        for bad in [
            "",
            "projects",
            "projects/",
            "projects/a/b",
            "a/b",
            "../x",
            "Work",
            "projects/../x",
            "a b",
        ] {
            assert!(!is_space_id(bad), "{bad}");
        }
    }

    #[test]
    fn two_versions_allow_only_what_both_allow() {
        let space = |all: bool, agents: &[&str], chats| Space {
            all_agents: all,
            agents: agents.iter().map(|a| a.to_string()).collect(),
            chats,
            ..Space::personal()
        };
        let mut a = space(true, &["x"], ChatMode::Full);
        a.restrict(&space(false, &["x", "y"], ChatMode::Nothing));
        assert!(!a.all_agents && a.open_to("x") && a.open_to("y") && !a.open_to("z"));
        assert_eq!(a.chats, ChatMode::Nothing);
        a.restrict(&space(false, &["y"], ChatMode::Full));
        assert!(!a.open_to("x") && a.open_to("y"));
    }
}
