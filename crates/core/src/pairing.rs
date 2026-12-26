//! Adding a computer with a one-time code.
//!
//! The person reads the code on the old computer and types it on the new one. Both sides leave
//! each other small files in the storage, encrypted with that code. The storage provider doesn't
//! know the code, so it can neither read these files nor make its own.
//!
//! Somebody else could have seen the code. So both computers also show a short number, and the
//! person compares the two and says yes on both sides:
//!
//! 1. The old computer offers. Its offer has its public key and the hash of a random value.
//! 2. The new computer asks, with a new key of its own.
//! 3. The old computer settles on this request, and only then reveals the random value.
//! 4. Both make the number out of these three messages.
//! 5. After the yes, the old computer signs its answer with the key from its offer.
//!
//! Somebody in between has to settle on their own messages before they know the random value. So
//! they can't try again and again until the numbers match. They have one chance in a million.
//!
//! A no always wins, on both sides, also while a yes is still on its way. See [`Refusal`].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::ids::{DeviceId, hex, random_bytes, unhex};
use crate::keychain::Keychain;
use crate::keys::{PairCode, PublicKey, SecretKey};
use crate::op::{Action, FORMAT, Heads, SignedGenesis, message};
use crate::remote::{Remote, RemoteError};
use crate::ring::Ring;
use crate::setup::{Joined, Opened, SetupError, clean_computer_name, exchange, join, removal};
use crate::store::{Store, StoreError, now_ms};
use crate::sync::SyncError;

/// How long a code can be used.
pub const VALID_MS: i64 = 30 * 60 * 1000;
const MAX_FILE: u64 = 256 << 10;

/// The messages. Their files are named like this.
const OFFER: &str = "offer";
const REQUEST: &str = "request";
const REVEAL: &str = "reveal";
const ANSWER: &str = "answer";
/// The person said no on the new computer.
const STOP: &str = "stop";

/// Every message says what it is, so that a copy of its file can't pass for another one.
#[derive(Serialize, Deserialize)]
struct Message<T> {
    what: String,
    content: T,
}

#[derive(Serialize, Deserialize)]
struct Offer {
    mytopus: u32,
    /// The old computer signs its answer with this key.
    key: PublicKey,
    /// Hash of the random value.
    hidden: String,
}

#[derive(Serialize, Deserialize)]
struct Request {
    key: PublicKey,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct Reveal {
    random: String,
    /// Hash of the request on which the old computer has settled.
    request: String,
}

#[derive(Serialize, Deserialize)]
struct SignedAnswer {
    answer: String,
    signature: String,
}

#[derive(Serialize, Deserialize)]
struct Answer {
    /// `None` means no.
    genesis: Option<SignedGenesis>,
    /// The newest changes that the old computer knows. The new one needs all of them.
    known: BTreeMap<DeviceId, Heads>,
}

impl SignedAnswer {
    /// The answer, if it comes from the owner of this key and belongs to this talk.
    fn read(&self, key: &PublicKey, talk: Talk) -> Option<Answer> {
        let is_real = key.verify(&talk.to_sign(&self.answer), &self.signature);
        is_real
            .then(|| serde_json::from_str(&self.answer).ok())
            .flatten()
    }
}

/// SHA-256 with a name, so that hashes for different purposes never mix. The lengths make sure
/// that nothing can move from one part to the next.
fn hash(purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in std::iter::once(&purpose.as_bytes()).chain(parts) {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

fn hide(random: &[u8; 32]) -> String {
    hex(&hash("mytopus/pair-hidden/v1", &[random]))
}

fn hash_request(text: &[u8]) -> String {
    hex(&hash("mytopus/pair-request/v1", &[text]))
}

/// Hash of everything that both computers have said until they show their number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Talk([u8; 32]);

impl Talk {
    fn new(offer: &[u8], request: &[u8], random: &[u8; 32]) -> Self {
        Self(hash("mytopus/pair-talk/v1", &[offer, request, random]))
    }

    /// Six digits, for example `123 456`.
    fn number(self) -> String {
        let hash = hash("mytopus/pair-number/v1", &[&self.0]);
        let start = hash.first_chunk().expect("a hash is longer than this");
        let number = u64::from_be_bytes(*start) % 1_000_000;
        format!("{:03} {:03}", number / 1000, number % 1000)
    }

    fn to_sign(self, answer: &str) -> Vec<u8> {
        message("mytopus/pair-answer/v1", &hex(&self.0), answer)
    }
}

fn file_name(code: &PairCode, what: &str) -> String {
    format!("pair/{}-{what}.age", code.meeting_id())
}

fn write<T: Serialize>(what: &str, content: T) -> Vec<u8> {
    let message = Message {
        what: what.to_owned(),
        content,
    };
    serde_json::to_vec(&message).expect("the message is valid JSON")
}

/// Whoever was here first stays. If somebody else was, the numbers show it.
fn put(remote: &dyn Remote, code: &PairCode, what: &str, text: &[u8]) -> Result<(), SetupError> {
    let data = code.seal(text).map_err(SyncError::from)?;
    match remote.put_new(&file_name(code, what), &data) {
        Ok(()) | Err(RemoteError::AlreadyExists(_)) => Ok(()),
        Err(e) => Err(SyncError::from(e).into()),
    }
}

/// A message as it has arrived.
struct Received<T> {
    text: Zeroizing<Vec<u8>>,
    content: T,
}

/// `None` if the file of this message is not there, not completely there yet, or not what it
/// should be.
fn get<T: DeserializeOwned>(
    remote: &dyn Remote,
    code: &PairCode,
    what: &str,
) -> Result<Option<Received<T>>, SetupError> {
    match remote.get(&file_name(code, what), MAX_FILE) {
        Ok(data) => {
            let Ok(text) = code.open(&data, MAX_FILE) else {
                return Ok(None);
            };
            let message = serde_json::from_slice::<Message<T>>(&text).ok();
            let message = message.filter(|message| message.what == what);
            Ok(message.map(|message| Received {
                text,
                content: message.content,
            }))
        }
        Err(RemoteError::NotFound(_)) => Ok(None),
        Err(e) => Err(SyncError::from(e).into()),
    }
}

/// Remove all messages. What is left over is encrypted and harmless.
fn clear(remote: &dyn Remote, code: &PairCode) {
    for what in [OFFER, REQUEST, REVEAL, ANSWER, STOP] {
        let _ = remote.delete(&file_name(code, what));
    }
}

/// A new computer that wants to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    name: String,
    key: PublicKey,
    request: String,
    talk: Talk,
}

impl Guest {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The id that the computer will have in the brain.
    pub fn id(&self) -> DeviceId {
        self.key.id()
    }

    /// The new computer shows the same number, unless somebody else is in between.
    pub fn number(&self) -> String {
        self.talk.number()
    }
}

/// The person's no to a new computer. Another thread can say it while [`Invitation::accept`] is
/// still busy with the yes, which can take a while.
#[derive(Debug, Clone)]
pub struct Refusal {
    guest: DeviceId,
    is_said: Arc<AtomicBool>,
    is_told: Arc<AtomicBool>,
    /// The file with the answer for the new computer.
    file: String,
    no: Vec<u8>,
}

impl Refusal {
    /// The computer that it is about.
    pub fn guest(&self) -> &DeviceId {
        &self.guest
    }

    /// From now on, no yes lets this computer in any more. Afterwards, call [`Self::shut_out`],
    /// because a yes from before could have done it already.
    pub fn say(&self) {
        self.is_said.store(true, Ordering::SeqCst);
    }

    pub fn is_said(&self) -> bool {
        self.is_said.load(Ordering::SeqCst)
    }

    /// If the new computer was let in, shut it out again. Says whether it was. Then it could have
    /// copied something in the meantime.
    pub fn shut_out(&self, store: &mut Store) -> Result<bool, StoreError> {
        self.say();
        store.write(|w| {
            let (store, guest) = (w.store(), &self.guest);
            let membership = &store.state().membership;
            if !membership.members.contains_key(guest) {
                return Ok(false);
            }
            let is_out = membership.is_out(guest) && !membership.is_contested(guest);
            if !is_out || store.counted().any(|entry| entry.op.dev == *guest) {
                // Nothing that it did in the meantime counts.
                w.add(removal(guest, Heads::new()))?;
            }
            Ok(true)
        })
    }

    /// Let the new computer know, so that nobody has to wait there. Does nothing if it was told
    /// before.
    pub fn tell(&self, remote: &dyn Remote) -> Result<(), SetupError> {
        if self.is_told.load(Ordering::SeqCst) {
            return Ok(());
        }
        let mut result = Ok(());
        // A yes that was on its way can arrive in between, but only once.
        for _ in 0..3 {
            // Perhaps there is a yes from before. It is worth nothing any more, but the new
            // computer would go on trying.
            remote.delete(&self.file).map_err(SyncError::from)?;
            result = remote.put_new(&self.file, &self.no);
            if !matches!(result, Err(RemoteError::AlreadyExists(_))) {
                break;
            }
        }
        result.map_err(SyncError::from)?;
        self.is_told.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// The side that already has the brain.
pub struct Invitation {
    code: PairCode,
    until: i64,
    /// The key of this computer.
    key: SecretKey,
    offer: Vec<u8>,
    random: [u8; 32],
    is_revealed: bool,
    guest: Option<Guest>,
    refusal: Option<Refusal>,
}

impl Invitation {
    /// `key` is the one that this computer has in the brain.
    pub fn new(remote: &dyn Remote, key: SecretKey) -> Result<Self, SetupError> {
        let random = random_bytes();
        let offer = Offer {
            mytopus: FORMAT,
            key: key.public(),
            hidden: hide(&random),
        };
        let invitation = Self {
            code: PairCode::generate(),
            until: now_ms() + VALID_MS,
            key,
            offer: write(OFFER, offer),
            random,
            is_revealed: false,
            guest: None,
            refusal: None,
        };
        put(remote, &invitation.code, OFFER, &invitation.offer)?;
        Ok(invitation)
    }

    /// From now on, for another time than [`VALID_MS`].
    pub fn valid_for(self, time: i64) -> Self {
        let until = now_ms() + time;
        Self { until, ..self }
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

    /// The new computer, once it has used the code. From then on, nobody can take its place.
    pub fn guest(&mut self, remote: &dyn Remote) -> Result<Option<&Guest>, SetupError> {
        if self.guest.is_none() {
            let request = get::<Request>(remote, &self.code, REQUEST)?;
            let request = request.filter(|request| request.content.key.is_valid());
            let Some(Received { text, content }) = request else {
                return Ok(None);
            };
            let guest = Guest {
                name: clean_computer_name(&content.name),
                key: content.key,
                request: hash_request(&text),
                talk: Talk::new(&self.offer, &text, &self.random),
            };
            self.refusal = Some(self.prepare_refusal(&guest)?);
            self.guest = Some(guest);
        }
        let Some(guest) = &self.guest else {
            return Ok(None);
        };
        if !self.is_revealed {
            let reveal = Reveal {
                random: hex(&self.random),
                request: guest.request.clone(),
            };
            put(remote, &self.code, REVEAL, &write(REVEAL, reveal))?;
            self.is_revealed = true;
        }
        Ok(Some(guest))
    }

    /// Whether the person said no on the new computer.
    pub fn is_stopped(&self, remote: &dyn Remote) -> Result<bool, SetupError> {
        Ok(get::<()>(remote, &self.code, STOP)?.is_some())
    }

    /// Whether the new computer still needs the messages. It removes them once it has the brain.
    pub fn is_open(&self, remote: &dyn Remote) -> Result<bool, SetupError> {
        Ok(get::<Offer>(remote, &self.code, OFFER)?.is_some())
    }

    /// The person has seen the same number on the new computer and said yes. Make it a part of
    /// the brain and give it the keys.
    ///
    /// After an error, this can be done again. But the new computer may be a part of the brain by
    /// then, so whoever gives up needs [`Self::refusal`].
    pub fn accept(
        &self,
        store: &mut Store,
        ring: &mut Ring,
        remote: &dyn Remote,
    ) -> Result<(), SetupError> {
        let (guest, refusal) = match (&self.guest, &self.refusal) {
            (Some(guest), Some(refusal)) => (guest, refusal),
            _ => return Err(SyncError::Incomplete.into()),
        };
        // As long as the storage can't be reached, nobody is let in, not even on this computer
        // alone.
        exchange(store, ring, remote)?;
        store.write(|w| {
            // Whoever says no does that first and then waits for this lock. So either it is seen
            // here, or this computer is shut out again right after this.
            if refusal.is_said() {
                return Err(SetupError::NotLetIn);
            }
            let membership = &w.store().state().membership;
            if membership.is_out(&guest.id()) {
                // It was removed in the meantime, and it never comes back with the same key.
                return Err(SetupError::NotLetIn);
            }
            if !membership.belongs(&guest.id()) {
                w.add(Action::DeviceAdd {
                    key: guest.key.clone(),
                    name: guest.name.clone(),
                })?;
            }
            Ok(())
        })?;
        // This also wraps all vault keys for the new computer.
        exchange(store, ring, remote)?;
        if refusal.is_said() {
            return Err(SetupError::NotLetIn);
        }
        let answer = Answer {
            genesis: Some(store.signed_genesis().clone()),
            known: store.newest(),
        };
        put(remote, &self.code, ANSWER, &self.sign(guest, &answer))
    }

    /// The way to say no, as soon as there is a guest.
    pub fn refusal(&self) -> Option<&Refusal> {
        self.refusal.as_ref()
    }

    fn prepare_refusal(&self, guest: &Guest) -> Result<Refusal, SetupError> {
        let no = Answer {
            genesis: None,
            known: BTreeMap::new(),
        };
        let no = self.code.seal(&self.sign(guest, &no));
        Ok(Refusal {
            guest: guest.id(),
            is_said: Arc::default(),
            is_told: Arc::default(),
            file: file_name(&self.code, ANSWER),
            no: no.map_err(SyncError::from)?,
        })
    }

    /// An answer as the new computer expects it.
    fn sign(&self, guest: &Guest, answer: &Answer) -> Vec<u8> {
        let answer = serde_json::to_string(answer).expect("the answer is valid JSON");
        let signed = SignedAnswer {
            signature: self.key.sign(&guest.talk.to_sign(&answer)),
            answer,
        };
        write(ANSWER, signed)
    }

    /// Remove the messages when the code is no longer used.
    pub fn clean_up(&self, remote: &dyn Remote) {
        clear(remote, &self.code);
    }
}

/// The new computer.
pub struct Joining {
    code: PairCode,
    name: String,
    key: SecretKey,
    until: i64,
    asked: Option<Asked>,
    said_yes: bool,
}

/// The person's no on the new computer. Another thread can say it while [`Joining::step`] is still
/// busy.
#[derive(Clone)]
pub struct Stop(PairCode);

impl Stop {
    /// The old computer hears of it, so that a yes there is worth nothing.
    pub fn tell(&self, remote: &dyn Remote) -> Result<(), SetupError> {
        put(remote, &self.0, STOP, &write(STOP, ()))
    }
}

/// What the new computer knows as soon as it has seen the offer.
struct Asked {
    offer: Received<Offer>,
    request_text: Vec<u8>,
    is_sent: bool,
    talk: Option<Talk>,
}

/// How far joining is.
pub enum Step {
    /// Nothing from the other computer yet, or the person there has not decided yet.
    Waiting,
    /// The person has to compare [`Joining::number`] with the other computer.
    Compare,
    Done(Box<Opened>),
    /// Somebody said no, or another computer has used the same code.
    Refused,
    Expired,
}

impl Joining {
    pub fn new(code: PairCode, computer: &str) -> Self {
        Self {
            code,
            name: clean_computer_name(computer),
            key: SecretKey::generate(),
            until: now_ms() + VALID_MS,
            asked: None,
            said_yes: false,
        }
    }

    /// From now on, for another time than [`VALID_MS`].
    pub fn valid_for(self, time: i64) -> Self {
        let until = now_ms() + time;
        Self { until, ..self }
    }

    /// What the other computer has to show as well, once both know it.
    pub fn number(&self) -> Option<String> {
        Some(self.asked.as_ref()?.talk?.number())
    }

    /// The person has seen this number on the other computer. Says whether it is the right one.
    pub fn say_yes(&mut self, number: &str) -> bool {
        let is_right = self.number().is_some_and(|right| right == number);
        self.said_yes |= is_right;
        is_right
    }

    /// The way to say no.
    pub fn stop(&self) -> Stop {
        Stop(self.code.clone())
    }

    /// Remove the messages once the brain has its place on this computer. Until then they are
    /// needed for one more try.
    pub fn clean_up(&self, remote: &dyn Remote) {
        clear(remote, &self.code);
    }

    /// Do the next thing that is possible. Call this every few seconds. If nothing comes of what
    /// was done after a yes, the same step can be done again.
    pub fn step(
        &mut self,
        home: &Path,
        keychain: &dyn Keychain,
        remote: &dyn Remote,
    ) -> Result<Step, SetupError> {
        let is_over = now_ms() > self.until;
        let still = || match is_over {
            true => Step::Expired,
            false => Step::Waiting,
        };
        if self.asked.is_none() {
            let Some(offer) = get::<Offer>(remote, &self.code, OFFER)? else {
                return Ok(still());
            };
            if offer.content.mytopus > FORMAT {
                return Err(SyncError::Newer.into());
            }
            let request = Request {
                key: self.key.public(),
                name: self.name.clone(),
            };
            self.asked = Some(Asked {
                offer,
                request_text: write(REQUEST, request),
                is_sent: false,
                talk: None,
            });
        }
        let Some(asked) = &mut self.asked else {
            return Ok(still());
        };
        if !asked.is_sent {
            put(remote, &self.code, REQUEST, &asked.request_text)?;
            asked.is_sent = true;
        }
        let talk = match asked.talk {
            Some(talk) => talk,
            None => {
                let reveal = get::<Reveal>(remote, &self.code, REVEAL)?;
                let Some(Reveal { random, request }) = reveal.map(|reveal| reveal.content) else {
                    return Ok(still());
                };
                let random = unhex::<32>(&random);
                let Some(random) = random.filter(|r| hide(r) == asked.offer.content.hidden) else {
                    return Ok(still());
                };
                if request != hash_request(&asked.request_text) {
                    return Ok(Step::Refused);
                }
                let talk = Talk::new(&asked.offer.text, &asked.request_text, &random);
                *asked.talk.insert(talk)
            }
        };
        let answer = get::<SignedAnswer>(remote, &self.code, ANSWER)?;
        let answer = answer.and_then(|answer| answer.content.read(&asked.offer.content.key, talk));
        let (genesis, known) = match answer {
            None if self.said_yes || is_over => return Ok(still()),
            None => return Ok(Step::Compare),
            Some(Answer { genesis: None, .. }) => return Ok(Step::Refused),
            Some(_) if !self.said_yes => return Ok(Step::Compare),
            Some(Answer {
                genesis: Some(genesis),
                known,
            }) => (genesis, known),
        };
        genesis.read().map_err(|_| SyncError::OtherBrain)?;
        let joined = join(home, keychain, remote, &self.key, &genesis, &known)?;
        Ok(match joined {
            Joined::Yes(opened) => Step::Done(opened),
            Joined::NotYet => Step::Waiting,
            Joined::No => Step::Refused,
        })
    }
}
