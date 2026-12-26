//! The person's computers: adding one, and removing one that was lost.

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

use mytopus_core::ids::DeviceId;
use mytopus_core::pairing::{Guest, Invitation};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{SetupError, remove_computer};
use mytopus_core::store::{Store, StoreError, now_ms};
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
pub(crate) struct Computer {
    id: String,
    name: String,
    this: bool,
    added: i64,
    last_seen: Option<i64>,
    pub removed: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct ShownCode {
    code: String,
    qr: String,
    until: i64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AddState {
    state: &'static str,
    name: Option<String>,
    /// The number that the other computer has to show as well.
    check: Option<String>,
}

/// What the person says after they have compared the numbers of both computers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Compared {
    pub yes: bool,
    /// The number that they have seen.
    #[serde(default)]
    pub check: Option<String>,
}

/// Another computer may join with a code.
pub(crate) struct Adding {
    invitation: Invitation,
    remote: Box<dyn Remote>,
    guest: Option<Guest>,
    /// How it ended, if it did.
    end: Option<&'static str>,
}

impl Adding {
    fn state(&self) -> AddState {
        let state = match self.end {
            Some(end) => end,
            None if self.invitation.is_over() => "expired",
            None if self.guest.is_some() => "asking",
            None => "waiting",
        };
        let guest = self.guest.as_ref();
        AddState {
            state,
            name: guest.map(|guest| guest.name().to_owned()),
            check: guest.filter(|_| state == "asking").map(Guest::number),
        }
    }

    /// Look whether the other computer has said something new.
    fn look(&mut self) -> Answer<()> {
        if self.end.is_some() || self.invitation.is_over() {
            return Ok(());
        }
        if self.guest.is_none() {
            self.guest = self.invitation.guest(&*self.remote)?.cloned();
        } else if self.invitation.is_stopped(&*self.remote)? {
            self.end = Some("refused");
        }
        Ok(())
    }
}

/// All computers that ever belonged to the brain, the present ones first.
pub(crate) fn computers_of(store: &Store) -> Vec<Computer> {
    let mut seen: BTreeMap<&DeviceId, i64> = BTreeMap::new();
    for entry in store.entries() {
        let last = seen.entry(&entry.op.dev).or_insert(entry.op.at);
        *last = entry.op.at.max(*last);
    }
    let me = store.me();
    let members = store.state().membership.members.iter();
    let mut computers: Vec<Computer> = members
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
    computers
}

impl Inner {
    pub(crate) fn computers_list(&self) -> Answer<Computers> {
        self.brain(|brain| {
            Ok(Computers {
                computers: computers_of(brain.store),
            })
        })
    }

    pub(crate) fn computers_add_start(&self) -> Answer<ShownCode> {
        let (config, key) =
            self.brain(|brain| Ok((brain.config.clone(), brain.store.key().clone())))?;
        let remote = self.remote(&config)?;
        // The new computer needs a complete copy, so bring it up to date in the meantime.
        self.signal.copy_now();
        let invitation = Invitation::new(&*remote, key)?;
        let code = invitation.code().show();
        let answer = ShownCode {
            qr: qr(&code),
            code: code.to_string(),
            until: invitation.until(),
        };
        let adding = Adding {
            invitation,
            remote,
            guest: None,
            end: None,
        };
        let mut slot = hold(&self.adding);
        *hold(&self.adding_seen) = Some(adding.state());
        let old = slot.replace(adding);
        drop(slot);
        if let Some(old) = old
            && old.end != Some("done")
        {
            old.invitation.clean_up(&*old.remote);
        }
        Ok(answer)
    }

    pub(crate) fn computers_add_status(&self) -> Answer<AddState> {
        let Ok(mut slot) = self.adding.try_lock() else {
            // Somebody else is asking the storage or letting the computer in right now.
            return hold(&self.adding_seen).clone().ok_or_else(no_code);
        };
        let adding = slot.as_mut().ok_or_else(no_code)?;
        adding.look()?;
        let state = adding.state();
        *hold(&self.adding_seen) = Some(state.clone());
        Ok(state)
    }

    pub(crate) fn computers_add_answer(&self, answer: Compared) -> Answer<()> {
        let mut slot = hold(&self.adding);
        let adding = slot.as_mut().ok_or_else(no_code)?;
        // Maybe the person has just said no on the other computer.
        adding.look()?;
        if adding.state().state != "asking" {
            return Err(no_code());
        }
        let guest = adding.guest.as_ref().ok_or_else(no_code)?;
        if !answer.yes {
            adding.end = Some("refused");
            return Ok(adding.invitation.refuse(&*adding.remote)?);
        }
        check_number(answer.check.as_deref(), Some(guest.number()))?;
        // The person knows about it, so this computer does not have to tell them.
        Config::change(&self.places.home, |config| {
            if let Some(known) = &mut config.known_keys {
                known.computers.insert(guest.id());
            }
        })?;
        // The work in the background may be using the storage right now.
        let mut tries = 0;
        loop {
            let result = self.own_brain(|brain| {
                let Adding {
                    invitation, remote, ..
                } = &*adding;
                Ok(invitation.accept(brain.store, brain.ring, &**remote))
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

/// A yes only counts for the number that the person has really seen.
pub(crate) fn check_number(seen: Option<&str>, right: Option<String>) -> Answer<()> {
    if seen.is_some() && seen == right.as_deref() {
        return Ok(());
    }
    Err(
        ApiError::new(Code::Changed, "This is not the number that is shown now.")
            .hint("Compare the numbers on both computers once more."),
    )
}

fn no_code() -> ApiError {
    ApiError::new(Code::Changed, "This code can't be used any more.")
        .hint("Start again to get a new code.")
}
