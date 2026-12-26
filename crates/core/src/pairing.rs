//! Adding a computer with a one-time code.
//!
//! The person reads the code on the old computer and types it on the new one. Both sides leave
//! each other small files in the storage, encrypted with that code. The storage provider doesn't
//! know the code, so it can neither read these files nor make its own. In the end the old
//! computer shows the name of the new one and the person says yes or no.

use std::collections::BTreeMap;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::ids::DeviceId;
use crate::keychain::Keychain;
use crate::keys::{PairCode, PublicKey, SecretKey};
use crate::op::{Action, FORMAT, SignedGenesis};
use crate::remote::{Remote, RemoteError};
use crate::ring::Ring;
use crate::setup::{Opened, SetupError, clean_computer_name, join};
use crate::store::{Store, now_ms};
use crate::sync::{SyncError, sync};

/// How long a code can be used.
pub const VALID_MS: i64 = 30 * 60 * 1000;
const MAX_FILE: u64 = 64 << 10;

#[derive(Serialize, Deserialize)]
struct OfferFile {
    mytopus: u32,
    until: i64,
}

/// A new computer that wants to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub key: PublicKey,
    pub name: String,
}

#[derive(Serialize, Deserialize)]
struct AnswerFile {
    /// `None` means no.
    genesis: Option<SignedGenesis>,
    /// Removed computers and replaced recovery kits, see [`Store::set_limits`].
    #[serde(default)]
    limits: BTreeMap<DeviceId, u64>,
}

fn file_name(code: &PairCode, what: &str) -> String {
    format!("pair/{}-{what}.age", code.meeting_id())
}

fn put<T: Serialize>(
    remote: &dyn Remote,
    code: &PairCode,
    what: &str,
    content: &T,
) -> Result<(), SetupError> {
    let text = serde_json::to_vec(content).expect("the message is valid JSON");
    let data = code.seal(&text).map_err(SyncError::from)?;
    match remote.put_new(&file_name(code, what), &data) {
        Ok(()) | Err(RemoteError::AlreadyExists(_)) => Ok(()),
        Err(e) => Err(SyncError::from(e).into()),
    }
}

/// `None` if the file is not there, or not completely there yet.
fn get<T: DeserializeOwned>(
    remote: &dyn Remote,
    code: &PairCode,
    what: &str,
) -> Result<Option<T>, SetupError> {
    match remote.get(&file_name(code, what), MAX_FILE) {
        Ok(data) => {
            let opened = code.open(&data, MAX_FILE).ok();
            Ok(opened.and_then(|text| serde_json::from_slice(&text).ok()))
        }
        Err(RemoteError::NotFound(_)) => Ok(None),
        Err(e) => Err(SyncError::from(e).into()),
    }
}

/// The side that already has the brain.
pub struct Invitation {
    code: PairCode,
    until: i64,
}

impl Invitation {
    pub fn new(remote: &dyn Remote) -> Result<Self, SetupError> {
        let invitation = Self {
            code: PairCode::generate(),
            until: now_ms() + VALID_MS,
        };
        let offer = OfferFile {
            mytopus: FORMAT,
            until: invitation.until,
        };
        put(remote, &invitation.code, "offer", &offer)?;
        Ok(invitation)
    }

    /// To be shown on the screen and typed on the new computer.
    pub fn code(&self) -> &PairCode {
        &self.code
    }

    pub fn until(&self) -> i64 {
        self.until
    }

    pub fn is_over(&self) -> bool {
        now_ms() > self.until
    }

    /// The new computer, once it has used the code.
    pub fn request(&self, remote: &dyn Remote) -> Result<Option<Request>, SetupError> {
        let request: Option<Request> = get(remote, &self.code, "request")?;
        Ok(request.filter(|r| r.key.is_valid()).map(|r| Request {
            name: clean_computer_name(&r.name),
            key: r.key,
        }))
    }

    /// The person said yes: make the new computer part of the brain and give it the keys.
    pub fn accept(
        &self,
        store: &mut Store,
        ring: &mut Ring,
        remote: &dyn Remote,
        request: &Request,
    ) -> Result<(), SetupError> {
        store.write(|w| {
            let members = &w.store().state().membership.members;
            if !members.contains_key(&request.key.id()) {
                w.add(Action::DeviceAdd {
                    key: request.key.clone(),
                    name: request.name.clone(),
                })?;
            }
            Ok::<_, crate::store::StoreError>(())
        })?;
        // This also wraps all vault keys for the new computer.
        let report = sync(store, ring, remote)?;
        if report.busy {
            return Err(crate::store::StoreError::Busy.into());
        }
        let answer = AnswerFile {
            genesis: Some(store.signed_genesis().clone()),
            limits: store.cuts(),
        };
        put(remote, &self.code, "answer", &answer)
    }

    /// The person said no.
    pub fn refuse(&self, remote: &dyn Remote) -> Result<(), SetupError> {
        let no = AnswerFile {
            genesis: None,
            limits: BTreeMap::new(),
        };
        put(remote, &self.code, "answer", &no)
    }

    /// Remove the messages when the code is no longer used.
    pub fn clean_up(&self, remote: &dyn Remote) {
        for what in ["offer", "request", "answer"] {
            // Left-over files are encrypted and harmless.
            let _ = remote.delete(&file_name(&self.code, what));
        }
    }
}

/// The new computer.
pub struct Joining {
    code: PairCode,
    name: String,
    key: SecretKey,
    asked: bool,
    until: i64,
}

/// How far joining is.
pub enum Step {
    /// Nothing from the other computer yet, or the person there has not decided yet.
    Waiting,
    Done(Box<Opened>),
    Refused,
    Expired,
}

impl Joining {
    pub fn new(code: PairCode, computer: &str) -> Self {
        Self {
            code,
            name: clean_computer_name(computer),
            key: SecretKey::generate(),
            asked: false,
            until: now_ms() + VALID_MS,
        }
    }

    /// Do the next thing that is possible. Call this every few seconds.
    pub fn step(
        &mut self,
        home: &Path,
        keychain: &dyn Keychain,
        remote: &dyn Remote,
    ) -> Result<Step, SetupError> {
        if !self.asked {
            let Some(offer) = get::<OfferFile>(remote, &self.code, "offer")? else {
                return Ok(if now_ms() > self.until {
                    Step::Expired
                } else {
                    Step::Waiting
                });
            };
            if offer.mytopus > FORMAT {
                return Err(SyncError::Newer.into());
            }
            if offer.until < now_ms() {
                return Ok(Step::Expired);
            }
            self.until = offer.until;
            let request = Request {
                key: self.key.public(),
                name: self.name.clone(),
            };
            put(remote, &self.code, "request", &request)?;
            self.asked = true;
        }
        let Some(answer) = get::<AnswerFile>(remote, &self.code, "answer")? else {
            return Ok(if now_ms() > self.until {
                Step::Expired
            } else {
                Step::Waiting
            });
        };
        let Some(genesis) = answer.genesis else {
            return Ok(Step::Refused);
        };
        genesis.read().map_err(|_| SyncError::OtherBrain)?;
        match join(home, keychain, remote, &self.key, &genesis, answer.limits)? {
            Some(opened) => {
                for what in ["offer", "request", "answer"] {
                    let _ = remote.delete(&file_name(&self.code, what));
                }
                Ok(Step::Done(Box::new(opened)))
            }
            None => Ok(Step::Waiting),
        }
    }
}
