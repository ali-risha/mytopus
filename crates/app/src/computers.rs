//! The person's computers: adding one, and removing one that was lost.

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

use mytopus_core::ids::DeviceId;
use mytopus_core::pairing::{Invitation, Request};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{SetupError, remove_computer};
use mytopus_core::store::{StoreError, now_ms};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::error::{Answer, ApiError, Code};
use crate::kit::qr;
use crate::{Inner, hold};

#[derive(Debug, Serialize)]
pub(crate) struct Computers {
    computers: Vec<Computer>,
}

#[derive(Debug, Serialize)]
struct Computer {
    id: String,
    name: String,
    this: bool,
    added: i64,
    last_seen: Option<i64>,
    removed: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct ShownCode {
    code: String,
    qr: String,
    until: i64,
}

#[derive(Debug, Serialize)]
pub(crate) struct AddState {
    state: &'static str,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnswerRequest {
    yes: bool,
}

/// Another computer may join with a code.
pub(crate) struct Adding {
    invitation: Invitation,
    remote: Box<dyn Remote>,
    request: Option<Request>,
    /// How it ended, if it did.
    end: Option<&'static str>,
}

impl Adding {
    fn state(&self) -> AddState {
        let state = match self.end {
            Some(end) => end,
            None if self.invitation.is_over() => "expired",
            None if self.request.is_some() => "asking",
            None => "waiting",
        };
        AddState {
            state,
            name: self.request.as_ref().map(|r| r.name.clone()),
        }
    }
}

impl Inner {
    pub(crate) fn computers_list(&self) -> Answer<Computers> {
        self.brain(|brain| {
            let mut seen: BTreeMap<&DeviceId, i64> = BTreeMap::new();
            for entry in brain.store.entries() {
                let last = seen.entry(&entry.op.dev).or_insert(entry.op.at);
                *last = entry.op.at.max(*last);
            }
            let me = brain.store.me();
            let members = &brain.store.state().membership.members;
            let mut computers: Vec<Computer> = members
                .iter()
                .map(|(id, member)| Computer {
                    id: id.to_string(),
                    name: member.name.clone(),
                    this: id == me,
                    added: member.added,
                    last_seen: if id == me {
                        Some(now_ms())
                    } else {
                        seen.get(id).copied()
                    },
                    removed: member.cut.is_some(),
                })
                .collect();
            computers.sort_by_key(|c| (c.removed, !c.this, c.added));
            Ok(Computers { computers })
        })
    }

    pub(crate) fn computers_add_start(&self) -> Answer<ShownCode> {
        let config = self.brain(|brain| Ok(brain.config.clone()))?;
        let remote = self.remote(&config)?;
        // The new computer needs a complete copy, so bring it up to date in the meantime.
        self.signal.copy_now();
        let invitation = Invitation::new(&*remote)?;
        let code = invitation.code().show();
        let answer = ShownCode {
            qr: qr(&code),
            code: code.to_string(),
            until: invitation.until(),
        };
        let adding = Adding {
            invitation,
            remote,
            request: None,
            end: None,
        };
        let old = hold(&self.adding).replace(adding);
        if let Some(old) = old
            && old.end != Some("done")
        {
            old.invitation.clean_up(&*old.remote);
        }
        Ok(answer)
    }

    pub(crate) fn computers_add_status(&self) -> Answer<AddState> {
        let Ok(mut slot) = self.adding.try_lock() else {
            return Ok(AddState {
                state: "waiting",
                name: None,
            });
        };
        let adding = slot.as_mut().ok_or_else(no_code)?;
        if adding.end.is_none() && adding.request.is_none() && !adding.invitation.is_over() {
            adding.request = adding.invitation.request(&*adding.remote)?;
        }
        Ok(adding.state())
    }

    pub(crate) fn computers_add_answer(&self, answer: AnswerRequest) -> Answer<()> {
        let mut slot = hold(&self.adding);
        let adding = slot.as_mut().ok_or_else(no_code)?;
        if adding.state().state != "asking" {
            return Err(no_code());
        }
        let request = adding.request.as_ref().ok_or_else(no_code)?;
        if !answer.yes {
            adding.invitation.refuse(&*adding.remote)?;
            adding.end = Some("expired");
            return Ok(());
        }
        // The person knows about it, so this computer does not have to tell them.
        Config::change(&self.places.home, |config| {
            if let Some(known) = &mut config.known_keys {
                known.computers.insert(request.key.id());
            }
        })?;
        // The work in the background may be using the storage right now.
        let mut tries = 0;
        loop {
            let result = self.own_brain(|brain| {
                Ok(adding
                    .invitation
                    .accept(brain.store, brain.ring, &*adding.remote, request))
            })?;
            match result {
                Ok(()) => break,
                Err(SetupError::Store(StoreError::Busy)) if tries < 60 => {
                    tries += 1;
                    thread::sleep(Duration::from_millis(500));
                }
                Err(e) => return Err(e.into()),
            }
        }
        adding.end = Some("done");
        self.signal.changed();
        Ok(())
    }

    pub(crate) fn computers_remove(&self, id: &str) -> Answer<()> {
        let id = DeviceId::parse(id).ok_or_else(ApiError::not_found)?;
        self.own_brain(|brain| {
            if id == *brain.store.me() {
                return Err(ApiError::new(
                    Code::NotAllowed,
                    "This is the computer you are using right now.",
                )
                .hint("Remove it from another one of your computers."));
            }
            let members = &brain.store.state().membership.members;
            let member = members.get(&id).ok_or_else(ApiError::not_found)?;
            if member.cut.is_some() {
                return Ok(());
            }
            if brain.config.place.is_some() {
                // Take in what it has changed so far. If the storage can't be reached, go on:
                // a stolen computer has to be shut out now.
                let _ = self.bring_copy_up_to_date(brain);
            }
            Ok(remove_computer(brain.store, &id)?)
        })?;
        self.signal.copy_now();
        Ok(())
    }
}

fn no_code() -> ApiError {
    ApiError::new(Code::Changed, "This code can't be used any more.")
        .hint("Start again to get a new code.")
}
