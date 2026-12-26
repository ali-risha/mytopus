//! Saved chats of all agents, and saving new ones.

use std::path::Path;
use std::time::{Duration, Instant};

use mytopus_agents::{ChatReader, ChatRef};
use mytopus_core::chat::Role;
use mytopus_core::chats::{ChatInfo, Chats, Hit, NewChat, continue_text, erase};
use mytopus_core::ids::ChatId;
use mytopus_core::items::Who;
use mytopus_core::spaces::ChatMode;
use mytopus_core::store::now_ms;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::areas::{area_for, keeps_chats};
use crate::config::Status;
use crate::error::{Answer, ApiError};
use crate::items::page;
use crate::show::Show;
use crate::{Brain, Inner, Move, hold};

/// Chats that are saved together. Other programs wait in the meantime.
const TOGETHER: usize = 20;
/// In the background, the chats of one agent are read for so long at most. The rest follows the
/// next time.
const LONGEST_ROUND: Duration = Duration::from_secs(60);

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct ListRequest {
    area: Option<String>,
    agent: Option<String>,
    query: Option<String>,
    offset: usize,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GetRequest {
    id: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ChatList {
    chats: Vec<ShownChat>,
    total: usize,
}

#[derive(Debug, Serialize)]
struct ShownChat {
    id: String,
    agent: String,
    agent_name: String,
    title: String,
    area: String,
    folder: Option<String>,
    started: Option<i64>,
    ended: Option<i64>,
    messages: usize,
    only_summary: bool,
    computer: String,
    hit: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct WholeChat {
    chat: ShownChat,
    messages: Vec<ShownMessage>,
    total: usize,
}

#[derive(Debug, Serialize)]
struct ShownMessage {
    role: &'static str,
    text: String,
    at: Option<i64>,
    tool: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Text {
    pub text: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Added {
    added: usize,
}

fn chat_id(text: &str) -> Answer<ChatId> {
    ChatId::parse(text).ok_or_else(|| mytopus_core::chats::ChatError::NotFound.into())
}

fn shown(show: &Show, info: ChatInfo, hit: Option<String>) -> ShownChat {
    ShownChat {
        id: info.id.to_string(),
        agent_name: show.agent(&info.agent),
        agent: info.agent,
        title: info.title,
        area: info.area,
        folder: info.folder,
        started: info.started,
        ended: info.ended,
        messages: info.messages,
        only_summary: info.only_summary,
        computer: show.computer(&info.computer),
        hit,
    }
}

impl Inner {
    pub(crate) fn chats_list(&self, request: ListRequest) -> Answer<ChatList> {
        let fits = |info: &ChatInfo| {
            request.area.as_ref().is_none_or(|a| *a == info.area)
                && request.agent.as_ref().is_none_or(|a| *a == info.agent)
        };
        let query = request.query.as_deref().unwrap_or_default().trim();
        let list = |brain: &mut Brain| {
            let chats = Chats::new(brain.store, brain.ring);
            let hits: Vec<Hit> = if query.is_empty() {
                let all = chats.list(&Who::Person)?.into_iter().filter(fits);
                all.map(|info| Hit { info, text: None }).collect()
            } else {
                chats.search(&Who::Person, query, fits)?
            };
            let show = brain.show();
            let range = page(request.offset, request.limit);
            Ok(ChatList {
                total: hits.len(),
                chats: hits
                    .into_iter()
                    .skip(range.start)
                    .take(range.len())
                    .map(|hit| shown(&show, hit.info, hit.text))
                    .collect(),
            })
        };
        if query.is_empty() {
            self.brain(list)
        } else {
            // Looking through all chats takes a moment.
            self.own_brain(list)
        }
    }

    pub(crate) fn chats_get(&self, request: GetRequest) -> Answer<WholeChat> {
        let id = chat_id(&request.id)?;
        self.brain(|brain| {
            let chats = Chats::new(brain.store, brain.ring);
            let (info, messages) = chats.read(&Who::Person, &id)?;
            let range = page(request.offset, request.limit);
            let total = messages.len();
            let messages = messages.into_iter().skip(range.start).take(range.len());
            Ok(WholeChat {
                chat: shown(&brain.show(), info, None),
                messages: messages
                    .map(|m| ShownMessage {
                        role: match m.role {
                            Role::User => "person",
                            Role::Assistant => "agent",
                            Role::Tool => "tool",
                        },
                        at: m.at.as_deref().and_then(|at| {
                            let time = OffsetDateTime::parse(at, &Rfc3339).ok()?;
                            i64::try_from(time.unix_timestamp_nanos() / 1_000_000).ok()
                        }),
                        text: m.text,
                        tool: m.tool,
                    })
                    .collect(),
                total,
            })
        })
    }

    pub(crate) fn chats_move(&self, request: Move) -> Answer<()> {
        let ids = request.ids.iter().map(|id| chat_id(id));
        let ids = ids.collect::<Answer<Vec<ChatId>>>()?;
        self.change(|brain| {
            if !brain.store.spaces().contains_key(&request.area) {
                return Err(mytopus_core::items::BrainError::NoArea.into());
            }
            let chats = Chats::new(brain.store, brain.ring);
            Ok(chats.move_to(&Who::Person, &ids, &request.area)?)
        })
    }

    pub(crate) fn chats_erase(&self, id: &str) -> Answer<()> {
        let id = chat_id(id)?;
        self.change(|brain| Ok(erase(brain.store, brain.ring, &Who::Person, &id)?))
    }

    pub(crate) fn chats_continue(&self, id: &str) -> Answer<Text> {
        let id = chat_id(id)?;
        self.brain(|brain| {
            let chats = Chats::new(brain.store, brain.ring);
            let (info, messages) = chats.read(&Who::Person, &id)?;
            let agent = brain.show().agent(&info.agent);
            Ok(Text {
                text: continue_text(&info, &agent, &messages),
            })
        })
    }

    pub(crate) fn chats_bring_in(&self) -> Answer<Added> {
        let added = self.own_brain(|brain| {
            if !keeps_chats(brain) {
                return Err(
                    ApiError::invalid("No area keeps chats at the moment.").hint(
                        "Choose in an area what should be saved of your chats, then try again.",
                    ),
                );
            }
            self.save_chats(brain, true)
        })?;
        self.signal.changed();
        Ok(Added { added })
    }

    fn readers<'a>(&'a self, brain: &'a Brain) -> impl Iterator<Item = &'a dyn ChatReader> {
        let connected = &brain.config.agents;
        let readers = self.known.readers.iter().map(|r| &**r);
        readers.filter(|r| connected.contains_key(r.agent()))
    }

    /// Note which chats the agents have now, so that only newer ones are saved by themselves.
    pub(crate) fn note_chats(&self, only: Option<&str>) -> Answer<()> {
        self.own_brain(|brain| {
            let chats = Chats::new(brain.store, brain.ring);
            for reader in self.readers(brain) {
                if only.is_none_or(|id| id == reader.agent())
                    && let Ok(list) = reader.list(&self.places.machine)
                {
                    chats.note(reader.agent(), &stamps(&list))?;
                }
            }
            Ok(())
        })
    }

    /// Save new and changed chats of the connected agents. Returns how many there were.
    pub(crate) fn save_chats(&self, brain: &Brain, also_old: bool) -> Answer<usize> {
        let mut saved = 0;
        if keeps_chats(brain) {
            for reader in self.readers(brain) {
                let result = self.save_chats_of(brain, reader, also_old);
                let id = reader.agent();
                let known = Status::load(&self.places.home)?.chats.get(id).cloned();
                if known.as_ref() != result.as_ref().err() {
                    Status::change(&self.places.home, |status| match &result {
                        Ok(_) => {
                            status.chats.remove(id);
                        }
                        Err(e) => {
                            status.chats.insert(id.into(), e.clone());
                        }
                    })?;
                }
                saved += result.unwrap_or(0);
            }
        }
        Status::change(&self.places.home, |status| status.chats_seen = now_ms())?;
        Ok(saved)
    }

    fn save_chats_of(
        &self,
        brain: &Brain,
        reader: &dyn ChatReader,
        also_old: bool,
    ) -> Answer<usize> {
        let machine = &self.places.machine;
        let chats = Chats::new(brain.store, brain.ring);
        let mut found = reader.list(machine)?;
        let changed = chats.changed(reader.agent(), &stamps(&found), also_old)?;
        found.retain(|chat| changed.contains(&chat.session));
        // One that can't be read must not stand in the way of the others.
        let name = |chat: &ChatRef| (reader.agent().to_owned(), chat.session.clone());
        let is_bad = |chat: &ChatRef| hold(&self.unreadable).contains(&name(chat));
        found.sort_by_cached_key(is_bad);
        let spaces = brain.store.spaces();
        let mut saved = 0;
        let mut problem = None;
        let start = Instant::now();
        let is_over = || !also_old && start.elapsed() > LONGEST_ROUND;
        for some in found.chunks(TOGETHER) {
            if is_over() {
                break;
            }
            let mut list = Vec::new();
            for chat in some {
                if is_over() {
                    break;
                }
                let content = match reader.read(machine, chat) {
                    Ok(content) => {
                        hold(&self.unreadable).remove(&name(chat));
                        content
                    }
                    Err(e) => {
                        hold(&self.unreadable).insert(name(chat));
                        problem = Some(ApiError::from(e));
                        continue;
                    }
                };
                let area = area_for(brain, content.folder.as_deref().map(Path::new));
                list.push(NewChat {
                    mode: spaces.get(&area).map_or(ChatMode::Nothing, |s| s.chats),
                    area,
                    chat: content,
                    stamp: chat.stamp.clone(),
                });
            }
            saved += chats.save(&list)?;
        }
        match problem {
            Some(problem) if saved == 0 => Err(problem),
            _ => Ok(saved),
        }
    }
}

fn stamps(list: &[ChatRef]) -> Vec<(String, String)> {
    list.iter()
        .map(|chat| (chat.session.clone(), chat.stamp.clone()))
        .collect()
}
