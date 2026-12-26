//! Facts, rules, skills and everything else in the brain.

use std::collections::{BTreeMap, BTreeSet};

use mytopus_agents::Tool;
use mytopus_agents::connectors::secrets;
use mytopus_core::ids::{ItemId, OpId};
use mytopus_core::items::{Draft, View, Who};
use mytopus_core::op::Kind;
use mytopus_core::search::{Document, rank};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agents::tool_logins;
use crate::error::{Answer, ApiError};
use crate::show::{By, FileDiff, Item, MAX_SHOWN, kind_name, shown_text, what_name};
use crate::{Brain, Inner, Move};

/// Kinds of things that the person can write.
const KINDS: [Kind; 7] = [
    Kind::Fact,
    Kind::Instruction,
    Kind::Skill,
    Kind::Tool,
    Kind::AgentFile,
    Kind::Task,
    Kind::Handoff,
];
const PAGE: usize = 50;
const MAX_PAGE: usize = 200;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct ListRequest {
    area: Option<String>,
    kind: Option<String>,
    query: Option<String>,
    deleted: bool,
    offset: usize,
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ItemList {
    items: Vec<Item>,
    total: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct Whole {
    item: Item,
    text: String,
    files: Vec<ShownFile>,
    fields: BTreeMap<String, String>,
    heads: Vec<String>,
    versions: Vec<ShownVersion>,
}

#[derive(Debug, Serialize)]
struct ShownFile {
    path: String,
    size: u64,
    text: Option<String>,
}

#[derive(Debug, Serialize)]
struct ShownVersion {
    version: String,
    at: i64,
    by: By,
    what: &'static str,
    current: bool,
    waiting: bool,
    rejected: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VersionRequest {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct OldVersion {
    title: String,
    text: String,
    diff: Vec<FileDiff>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub kind: String,
    pub area: String,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub tags: Option<BTreeSet<String>>,
    #[serde(default)]
    pub files: Option<Vec<NewFile>>,
    #[serde(default)]
    pub heads: Option<Vec<String>>,
    #[serde(default)]
    pub even_if_secret: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewFile {
    path: String,
    text: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct NewId {
    pub id: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Erased {
    still_seen: Vec<StillSeen>,
}

/// A place outside of the brain where an erased text still is.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StillSeen {
    pub agent_name: String,
    pub path: String,
}

pub(crate) fn item_id(text: &str) -> Answer<ItemId> {
    ItemId::parse(text).ok_or_else(ApiError::not_found)
}

pub(crate) fn version_id(text: &str) -> Answer<OpId> {
    OpId::parse(text).ok_or_else(ApiError::not_found)
}

fn item_ids(texts: &[String]) -> Answer<Vec<ItemId>> {
    texts.iter().map(|text| item_id(text)).collect()
}

pub(crate) fn page(offset: usize, limit: Option<usize>) -> std::ops::Range<usize> {
    let limit = limit.unwrap_or(PAGE).min(MAX_PAGE);
    offset..offset.saturating_add(limit)
}

/// Words that are the same except for spaces and upper and lower case.
pub(crate) fn plain_words(text: &str) -> String {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

/// Tool connections are JSON. Say so before an agent stumbles over it, and keep the name right,
/// also in the labels of its logins.
pub(crate) fn tool_text(title: &str, text: &str) -> Answer<String> {
    let title = title.trim();
    let mut fields: BTreeMap<String, Value> = serde_json::from_str(text).unwrap_or_default();
    fields.entry("name".into()).or_insert_with(|| title.into());
    let tool: Tool = serde_json::to_value(fields)
        .and_then(serde_json::from_value)
        .map_err(|_| {
            ApiError::invalid("This is not a tool connection that Mytopus understands.").hint(
                "It needs a \"type\". For \"stdio\" it also needs a \"command\", for \"http\" a \"url\".",
            )
        })?;
    let tool = secrets::rename(&tool, title);
    if let Some(label) = secrets::foreign_label(&tool) {
        let message = format!("The login “{label}” belongs to another tool connection.");
        let hint = format!("The names of its own logins start with “{title}/”.");
        return Err(ApiError::invalid(message).hint(hint));
    }
    Ok(serde_json::to_string_pretty(&tool).expect("a tool is valid JSON"))
}

/// Everything the person sees in lists, also what still waits.
pub(crate) fn all_items(brain: &Brain) -> Vec<View> {
    let mut views = brain.store.views(&Who::Person);
    let waiting: BTreeSet<ItemId> = brain.store.waiting().into_iter().map(|w| w.id).collect();
    views.extend(waiting.iter().filter_map(|id| brain.store.proposed(id)));
    views.retain(|v| v.kind != Kind::Space);
    views.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
    views
}

impl Inner {
    pub(crate) fn items_list(&self, request: ListRequest) -> Answer<ItemList> {
        self.brain(|brain| {
            let mut views = if request.deleted {
                brain.store.deleted()
            } else {
                all_items(brain)
            };
            views.retain(|view| {
                view.kind != Kind::Space
                    && request.area.as_ref().is_none_or(|a| *a == view.body.space)
                    && request
                        .kind
                        .as_ref()
                        .is_none_or(|k| k == kind_name(view.kind))
            });
            let query = request.query.as_deref().unwrap_or_default().trim();
            if !query.is_empty() {
                let texts: Vec<String> = views
                    .iter()
                    .map(|v| {
                        let tags: Vec<&str> = v.body.tags.iter().map(String::as_str).collect();
                        format!("{}\n{}", v.body.text, tags.join(" "))
                    })
                    .collect();
                let documents: Vec<Document> = views
                    .iter()
                    .zip(&texts)
                    .map(|(view, text)| Document {
                        title: &view.body.name,
                        text,
                    })
                    .collect();
                let found = rank(query, &documents);
                views = found.into_iter().map(|(i, _)| views[i].clone()).collect();
            }
            let range = page(request.offset, request.limit);
            let show = brain.show();
            Ok(ItemList {
                total: views.len(),
                items: views
                    .iter()
                    .skip(range.start)
                    .take(range.len())
                    .map(|view| show.item(view, request.deleted))
                    .collect(),
            })
        })
    }

    pub(crate) fn items_get(&self, id: &str) -> Answer<Whole> {
        let id = item_id(id)?;
        self.brain(|brain| {
            let store = &*brain.store;
            let here = store
                .view(&Who::Person, &id)
                .or_else(|| store.proposed(&id));
            let (view, deleted) = match here {
                Some(view) => (view, false),
                None => {
                    let gone = store.deleted().into_iter().find(|v| v.id == id);
                    (gone.ok_or_else(ApiError::not_found)?, true)
                }
            };
            let show = brain.show();
            let files = view.body.files.iter().map(|(path, file)| {
                let data = store.file(file).filter(|d| d.len() <= MAX_SHOWN);
                ShownFile {
                    path: path.clone(),
                    size: file.size,
                    text: data.and_then(|d| String::from_utf8(d).ok()),
                }
            });
            let versions = store.history(&id).into_iter().map(|h| ShownVersion {
                current: view.heads.contains(&h.version) && !h.waiting,
                version: h.version.to_string(),
                at: h.at,
                by: show.by(&h.by, &h.dev),
                what: what_name(h.what),
                waiting: h.waiting,
                rejected: h.rejected,
            });
            Ok(Whole {
                item: show.item(&view, deleted),
                text: shown_text(view.kind, &view.body),
                files: files.collect(),
                fields: view.body.fields.clone(),
                heads: view.heads.iter().map(ToString::to_string).collect(),
                versions: versions.collect(),
            })
        })
    }

    pub(crate) fn items_version(&self, request: VersionRequest) -> Answer<OldVersion> {
        let (id, version) = (item_id(&request.id)?, version_id(&request.version)?);
        self.brain(|brain| {
            let step = brain.store.step(&id, &version);
            let step = step.ok_or_else(ApiError::not_found)?;
            let kind = brain.store.state().items[&id].kind;
            let diff = brain
                .show()
                .diff(kind, step.before.as_deref(), step.after.as_deref());
            // A deletion has no content of its own, so show what was deleted.
            let body = step.after.or(step.before).ok_or_else(ApiError::not_found)?;
            Ok(OldVersion {
                title: body.name.clone(),
                text: shown_text(kind, &body),
                diff,
            })
        })
    }

    pub(crate) fn items_save(&self, request: SaveRequest) -> Answer<NewId> {
        let kind = KINDS.into_iter().find(|k| kind_name(*k) == request.kind);
        let kind = kind.ok_or_else(|| ApiError::invalid("Mytopus can't save this kind."))?;
        let title = request.title.trim();
        if title.is_empty() {
            return Err(ApiError::invalid("The title is empty.").hint("Write a short title."));
        }
        let text = match kind {
            Kind::Tool => tool_text(title, &request.text)?,
            _ => request.text,
        };
        let heads = request.heads.map(|heads| {
            let heads = heads.iter().map(|text| version_id(text));
            heads.collect::<Answer<Vec<OpId>>>()
        });
        let files = request.files.unwrap_or_default().into_iter();
        let mut draft = Draft {
            item: request.id.as_deref().map(item_id).transpose()?,
            tags: request.tags,
            files: files.map(|f| (f.path, Some(f.text.into_bytes()))).collect(),
            heads: heads.transpose()?,
            even_if_secret: request.even_if_secret,
            ..Draft::new(kind, &request.area, title, &text)
        };
        let (id, old) = self.change(|brain| {
            let id = draft.item.as_ref();
            let old = id.and_then(|id| brain.store.view(&Who::Person, id));
            if old.is_none() {
                // It was deleted or still waits. The versions are only checked against current ones.
                draft.heads = None;
            }
            let saved = brain.store.save(&Who::Person, draft)?;
            Ok((saved.id.to_string(), old))
        })?;
        if let Some(old) = old.filter(|old| old.kind == Kind::Tool && old.body.name != title) {
            // Otherwise the person enters them once more, as on every new computer.
            let _ = self.rename_secrets(&old.body.name, title);
        }
        Ok(NewId { id })
    }

    pub(crate) fn items_delete(&self, ids: &[String]) -> Answer<()> {
        let ids = item_ids(ids)?;
        self.change(|brain| {
            not_areas(brain, &ids)?;
            Ok(brain.store.delete(&Who::Person, &ids)?)
        })
    }

    pub(crate) fn items_restore(&self, ids: &[String]) -> Answer<()> {
        let ids = item_ids(ids)?;
        self.change(|brain| Ok(brain.store.restore(&Who::Person, &ids)?))
    }

    pub(crate) fn items_move(&self, request: Move) -> Answer<()> {
        let ids = item_ids(&request.ids)?;
        self.change(|brain| Ok(brain.store.move_items(&Who::Person, &ids, &request.area)?))
    }

    /// Erase something for good, also from the brain folder, the history and the agents' files,
    /// and say where else on this computer the text still is.
    pub(crate) fn items_erase(&self, id: &str) -> Answer<Erased> {
        let id = item_id(id)?;
        let (texts, logins) = self.change(|brain| {
            not_areas(brain, std::slice::from_ref(&id))?;
            let logins = brain
                .store
                .view(&Who::Person, &id)
                .map(|view| tool_logins(&view));
            let history = brain.store.history(&id);
            let texts: BTreeSet<String> = history
                .iter()
                .filter_map(|h| brain.store.step(&id, &h.version)?.after)
                .map(|body| plain_words(&body.text))
                .filter(|text| !text.is_empty())
                .collect();
            brain.store.forget(&Who::Person, &id)?;
            Ok((texts, logins.unwrap_or_default()))
        })?;
        self.drop_secrets(&logins)?;
        self.clean_after_erasing();
        Ok(Erased {
            still_seen: self.where_seen(&texts),
        })
    }
}

/// Areas are only changed in the list of areas.
fn not_areas(brain: &Brain, ids: &[ItemId]) -> Answer<()> {
    let items = &brain.store.state().items;
    if ids
        .iter()
        .any(|id| items.get(id).is_some_and(|i| i.kind == Kind::Space))
    {
        return Err(ApiError::invalid(
            "An area can be changed in the list of areas.",
        ));
    }
    Ok(())
}
