//! What happened in the brain, and taking it back.

use mytopus_core::items::{Happened, What, Who};
use mytopus_core::op::Kind;
use serde::{Deserialize, Serialize};

use crate::Inner;
use crate::error::Answer;
use crate::items::{VersionRequest, item_id, version_id};
use crate::show::{By, kind_name, what_name};

const GROUPS: usize = 20;
const MAX_GROUPS: usize = 100;
/// Changes that are further apart don't belong together.
const PAUSE_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct ListRequest {
    before: Option<i64>,
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Activity {
    groups: Vec<Group>,
    more: bool,
}

/// Changes that one agent or person made one after the other.
#[derive(Debug, Serialize)]
struct Group {
    key: String,
    by: By,
    from: i64,
    to: i64,
    changes: Vec<Change>,
}

#[derive(Debug, Serialize)]
struct Change {
    id: String,
    version: String,
    kind: &'static str,
    area: String,
    title: String,
    what: &'static str,
    at: i64,
    can_undo: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChatRequest {
    agent: String,
    session: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Undone {
    undone: usize,
    left: Vec<Left>,
}

#[derive(Debug, Serialize)]
struct Left {
    id: String,
    title: String,
    why: String,
}

impl Inner {
    pub(crate) fn activity_list(&self, request: ListRequest) -> Answer<Activity> {
        let limit = request.limit.unwrap_or(GROUPS).clamp(1, MAX_GROUPS);
        self.brain(|brain| {
            let show = brain.show();
            let happened = brain.store.happened().into_iter().filter(|h| {
                !h.waiting && !h.rejected && request.before.is_none_or(|before| h.at < before)
            });
            let mut groups: Vec<Group> = Vec::new();
            let mut more = false;
            for Happened {
                id,
                kind,
                version,
                at,
                dev,
                by,
                space,
                name,
                what,
                ..
            } in happened
            {
                let by = show.by(&by, &dev);
                let fits = groups
                    .last()
                    .is_some_and(|g| g.by == by && g.from - at < PAUSE_MS);
                if !fits {
                    // The next page starts before the last time here, so never cut within one.
                    let last = groups.last().map(|g| g.from);
                    if groups.len() >= limit && last != Some(at) {
                        more = true;
                        break;
                    }
                    groups.push(Group {
                        key: version.to_string(),
                        by,
                        from: at,
                        to: at,
                        changes: Vec::new(),
                    });
                }
                // Taking back a new area would leave its things without one.
                let is_new_area = kind == Kind::Space && what == What::Created;
                let group = groups.last_mut().expect("there is one now");
                group.from = at;
                group.changes.push(Change {
                    can_undo: !is_new_area && brain.store.can_undo(&id, &version),
                    id: id.to_string(),
                    version: version.to_string(),
                    kind: kind_name(kind),
                    area: space,
                    title: name,
                    what: what_name(what),
                    at,
                });
            }
            Ok(Activity { groups, more })
        })
    }

    pub(crate) fn activity_undo(&self, request: VersionRequest) -> Answer<()> {
        let (id, version) = (item_id(&request.id)?, version_id(&request.version)?);
        self.change(|brain| Ok(brain.store.undo(&Who::Person, &id, &version)?))
    }

    pub(crate) fn activity_undo_chat(&self, request: ChatRequest) -> Answer<Undone> {
        self.change(|brain| {
            let ChatRequest { agent, session } = &request;
            let (undone, left) = brain.store.undo_session(&Who::Person, agent, session)?;
            let left = left.into_iter().map(|one| Left {
                id: one.id.to_string(),
                title: one.name,
                why: "It was changed again afterwards.".into(),
            });
            Ok(Undone {
                undone,
                left: left.collect(),
            })
        })
    }
}
