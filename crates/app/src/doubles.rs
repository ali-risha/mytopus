//! Things that are in the brain twice, for example because two computers brought in the same. The
//! person keeps one of them. Mytopus never decides that by itself.

use std::collections::{BTreeMap, BTreeSet};

use mytopus_core::body::{Body, FileRef};
use mytopus_core::ids::ItemId;
use mytopus_core::items::{View, Who};
use mytopus_core::op::Kind;
use mytopus_core::store::Store;
use serde::{Deserialize, Serialize};

use crate::Inner;
use crate::brief::{SOURCE, SOURCE_AGENT, SOURCE_NAME};
use crate::config::Config;
use crate::error::{Answer, ApiError, Code};
use crate::items::{item_id, item_ids};
use crate::show::{By, Show, kind_name, shown_text};

/// The person can go through them bit by bit.
const MAX_SHOWN: usize = 100;
/// Hardly anybody ever keeps more. For one of them, the person is asked again then.
const MAX_KEPT: usize = 1000;

#[derive(Debug, Serialize)]
pub(crate) struct Double {
    /// Of the first one, so that it can be opened.
    id: String,
    kind: &'static str,
    area: String,
    title: String,
    text: String,
    items: Vec<Same>,
}

/// One of the things that say the same.
#[derive(Debug, Serialize)]
struct Same {
    id: String,
    title: String,
    by: By,
    /// When it was first saved
    at: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KeepRequest {
    /// Every one of them, as the person has seen them.
    ids: Vec<String>,
    /// The one that stays. Without it, all of them do.
    #[serde(default)]
    keep: Option<String>,
}

/// What has to be the same. Where only one of them has a tag or a file, that would get lost.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Content<'a> {
    kind: &'static str,
    area: &'a str,
    /// Of what agents find by its name
    name: String,
    text: &'a str,
    tags: &'a BTreeSet<String>,
    files: Vec<(&'a str, String)>,
    fields: Vec<(&'a str, &'a str)>,
}

impl<'a> Content<'a> {
    fn of(kind: Kind, body: &'a Body) -> Self {
        let has_name = !matches!(kind, Kind::Fact | Kind::Instruction);
        let file = |(path, file): (&'a String, &'a FileRef)| (path.as_str(), format!("{file:?}"));
        let fields = body.fields.iter();
        // Where it came from does not change what it says.
        let fields = fields
            .filter(|(name, _)| ![SOURCE, SOURCE_NAME, SOURCE_AGENT].contains(&name.as_str()));
        Self {
            kind: kind_name(kind),
            area: &body.space,
            name: if has_name {
                body.name.to_lowercase()
            } else {
                String::new()
            },
            text: body.text.trim(),
            tags: &body.tags,
            files: body.files.iter().map(file).collect(),
            fields: fields
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect(),
        }
    }
}

/// Stands for these things together. If another one comes, that is something new.
fn mark(views: &[View]) -> String {
    let ids: BTreeSet<&str> = views.iter().map(|view| view.id.as_str()).collect();
    ids.into_iter().collect::<Vec<_>>().join(" ")
}

/// Everything that is there more than once, the oldest one of each first.
fn find(store: &Store, config: &Config) -> Vec<Vec<View>> {
    let views = store.views(&Who::Person).into_iter().filter(|view| {
        let is_right = matches!(
            view.kind,
            Kind::Fact | Kind::Instruction | Kind::Skill | Kind::Tool | Kind::AgentFile
        );
        // First the person decides about what is new in one of them.
        let item = store.state().items.get(&view.id);
        is_right
            && view.conflict.is_empty()
            && item.is_some_and(|item| item.waiting().is_empty())
            && !(view.body.text.trim().is_empty() && view.body.files.is_empty())
    });
    let views: Vec<View> = views.collect();
    let mut same: BTreeMap<Content, Vec<&View>> = BTreeMap::new();
    for view in &views {
        let content = Content::of(view.kind, &view.body);
        same.entry(content).or_default().push(view);
    }
    let groups = same.into_values().filter(|group| group.len() > 1);
    let mut groups: Vec<Vec<View>> = groups
        .map(|group| {
            let mut group: Vec<View> = group.into_iter().cloned().collect();
            group.sort_by(|a, b| (a.body.created, &a.id).cmp(&(b.body.created, &b.id)));
            group
        })
        .filter(|group| !config.kept_doubles.contains(&mark(group)))
        .collect();
    groups.sort_by_key(|group| group.iter().map(|view| view.id.clone()).min());
    groups
}

pub(crate) fn count(store: &Store, config: &Config) -> usize {
    find(store, config).len().min(MAX_SHOWN)
}

pub(crate) fn list(store: &Store, config: &Config, show: &Show) -> Vec<Double> {
    let groups = find(store, config).into_iter().take(MAX_SHOWN);
    let shown = groups.filter_map(|group| {
        let first = group.first()?;
        let items = group.iter().map(|view| Same {
            id: view.id.to_string(),
            title: view.body.name.clone(),
            by: show.by(&view.body.by, &view.dev),
            at: view.body.created,
        });
        Some(Double {
            id: first.id.to_string(),
            kind: kind_name(first.kind),
            area: first.body.space.clone(),
            title: first.body.name.clone(),
            text: shown_text(first.kind, &first.body),
            items: items.collect(),
        })
    });
    shown.collect()
}

impl Inner {
    /// Keep one of several things that say the same, or all of them. The others can be brought back.
    pub(crate) fn waiting_keep(&self, request: KeepRequest) -> Answer<()> {
        let ids: BTreeSet<ItemId> = item_ids(&request.ids)?.into_iter().collect();
        let keep = request.keep.as_deref().map(item_id).transpose()?;
        if keep.as_ref().is_some_and(|keep| !ids.contains(keep)) {
            return Err(ApiError::invalid("Choose one of these to keep."));
        }
        self.change(|brain| {
            // Only as long as they really say the same, so nothing gets lost.
            let groups = find(brain.store, &brain.config);
            let is_this = |group: &&Vec<View>| {
                group.len() == ids.len() && group.iter().all(|view| ids.contains(&view.id))
            };
            let Some(group) = groups.iter().find(is_this) else {
                return Err(
                    ApiError::new(Code::Changed, "These are not the same any more.")
                        .hint("Look at the list once more."),
                );
            };
            if let Some(keep) = keep {
                let others = ids.into_iter().filter(|id| *id != keep);
                let others: Vec<ItemId> = others.collect();
                return Ok(brain.store.delete(&Who::Person, &others)?);
            }
            let mark = mark(group);
            Config::change(&self.places.home, |config| {
                if config.kept_doubles.len() >= MAX_KEPT {
                    config.kept_doubles.pop_first();
                }
                config.kept_doubles.insert(mark);
            })?;
            Ok(())
        })
    }
}
