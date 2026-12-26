//! Writes a history as the program does: with real keys, hashes and signatures.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use mytopus_core::ids::{ChatId, DeviceId, Digest, ItemId, KeyId, OpId, VaultId};
use mytopus_core::keys::{PublicKey, SecretKey, VaultKey};
use mytopus_core::op::{
    Action, FORMAT, Genesis, Heads, Kind, MAX_TIME, Op, Signed, SignedGenesis, recovery_proof,
};
use mytopus_core::state::{Entry, Logs};

use super::reference::{Act, Change, FIRST_DEVICE, FIRST_KEY, FIRST_KIT, History, Key, Signer};
use super::set::Set;

/// Whether the program takes in every change that is signed with a kit, as rule 3 wants it now. As
/// long as it does not, a kit signs something unknown here instead of contents and vault keys. That
/// does nothing either, and has always been taken in.
const KITS_CAN_SIGN_EVERYTHING: bool = false;

/// A key pair, and what is often needed of it.
pub struct Holder {
    pub secret: SecretKey,
    pub public: PublicKey,
    device: DeviceId,
    kit: DeviceId,
    /// What a new kit with this key signs.
    proof: String,
}

/// The first record, which is the same for all histories.
pub struct Start {
    pub signed: SignedGenesis,
    pub genesis: Genesis,
    pub vault: VaultId,
}

/// It takes a moment to make keys. So all histories share them.
pub fn holder(number: usize) -> &'static Holder {
    static HOLDERS: [OnceLock<Holder>; 64] = [const { OnceLock::new() }; 64];
    HOLDERS[number].get_or_init(|| {
        let secret = secret(number);
        let public = secret.public();
        Holder {
            device: public.id(),
            kit: public.kit_id(),
            proof: recovery_proof(&start().vault, &secret),
            public,
            secret,
        }
    })
}

fn secret(number: usize) -> SecretKey {
    static SECRETS: [OnceLock<SecretKey>; 64] = [const { OnceLock::new() }; 64];
    SECRETS[number].get_or_init(SecretKey::generate).clone()
}

pub fn vault_key(key: Key) -> &'static VaultKey {
    static KEYS: [OnceLock<VaultKey>; 128] = [const { OnceLock::new() }; 128];
    KEYS[key].get_or_init(VaultKey::generate)
}

/// The vault key with this id.
pub fn key_with(id: &KeyId) -> Option<Key> {
    static NUMBERS: OnceLock<HashMap<KeyId, Key>> = OnceLock::new();
    let numbers = || (0..128).map(|key| (vault_key(key).id().clone(), key));
    NUMBERS.get_or_init(|| numbers().collect()).get(id).copied()
}

pub fn start() -> &'static Start {
    static START: OnceLock<Start> = OnceLock::new();
    START.get_or_init(|| {
        let (device, kit) = (secret(number_of(0, false)), secret(number_of(0, true)));
        let signed = SignedGenesis::new(&device, "A", &kit, vault_key(FIRST_KEY).id(), 0);
        Start {
            genesis: signed.read().expect("both have signed it"),
            vault: signed.id(),
            signed,
        }
    })
}

/// The number of the key pair of a device or kit, if there are so many others of its kind before it.
fn number_of(others: usize, is_kit: bool) -> usize {
    2 * others + usize::from(is_kit)
}

/// A history in the form in which the program knows it.
#[derive(Clone)]
pub struct Real {
    pub history: History,
    /// Somebody uses the keys of the devices for the kits as well.
    has_shared_keys: bool,
    holders: Vec<&'static Holder>,
    entries: Vec<Entry>,
    places: HashMap<OpId, usize>,
}

impl Real {
    pub fn new(history: &History, has_shared_keys: bool) -> Self {
        let mut real = Self {
            history: history.clone(),
            has_shared_keys,
            holders: Vec::new(),
            entries: Vec::new(),
            places: HashMap::new(),
        };
        real.get_holders();
        for place in history.all().iter() {
            // No two changes have the same time, so they are never the same.
            let at = 1000 * history.change(place).at + place as i64;
            real.write(place, at);
        }
        real
    }

    fn get_holders(&mut self) {
        for signer in self.holders.len()..self.history.signers().len() {
            let is_kit = self.history.is_kit(signer);
            let same_kind = (0..signer).filter(|other| self.history.is_kit(*other) == is_kit);
            let others = same_kind.count();
            let has_own_key = !self.has_shared_keys || signer == FIRST_KIT;
            let number = number_of(others, is_kit && has_own_key);
            self.holders.push(holder(number));
        }
    }

    /// Somebody signs one more thing as the program does, and everybody else can get it.
    pub fn sign(&mut self, by: Signer, on_this_computer: Set, act: Act, now: i64) -> usize {
        self.get_holders();
        let change = self.history.as_the_program_signs(by, on_this_computer, act);
        let last = change.prev.iter().map(|other| self.time(other));
        // "Always later than the previous one, even if the clock was set back."
        let at = last.max().map_or(0, |last| last + 1).max(now);
        let place = self.history.push(change);
        self.write(place, at);
        place
    }

    fn write(&mut self, place: usize, at: i64) {
        let change = self.history.change(place);
        let mut seen: BTreeMap<DeviceId, Heads> = BTreeMap::new();
        for other in change.seen.iter() {
            let author = self.id(self.history.change(other).by).clone();
            seen.entry(author).or_default().insert(self.op_id(other));
        }
        let mut op = Op {
            v: FORMAT,
            dev: self.id(change.by).clone(),
            seq: change.number,
            prev: self.heads(change.prev),
            seen,
            at,
            action: self.action(place, change),
        };
        if change.broken {
            break_content(&mut op, place);
        }
        let id = OpId::of(op.to_text().as_bytes());
        let is_new = self.places.insert(id.clone(), place).is_none();
        assert!(is_new, "two changes are the same");
        self.entries.push(Entry { id, op });
    }

    fn action(&self, place: usize, change: &Change) -> Action {
        let is_for_devices = matches!(change.act, Act::Save | Act::NewKey { .. });
        if is_for_devices && self.history.is_kit(change.by) && !KITS_CAN_SIGN_EVERYTHING {
            return Action::Unknown;
        }
        match &change.act {
            Act::Save => something_else(place),
            Act::Add(who) => Action::DeviceAdd {
                key: self.holders[*who].public.clone(),
                name: self.history.signer_name(*who).to_owned(),
            },
            Act::Remove { who, last } => Action::DeviceRemove {
                device: self.id(*who).clone(),
                last: self.heads(*last),
            },
            Act::NewKit { kit, old } => {
                let old = old.iter();
                let old = old.map(|(who, last)| (self.id(*who).clone(), self.heads(*last)));
                Action::RecoverySet {
                    key: self.holders[*kit].public.clone(),
                    proof: self.holders[*kit].proof.clone(),
                    old: old.collect(),
                }
            }
            Act::NewKey { key, proof } => {
                // Whoever does not have the key can only copy the proof of somebody else.
                let other = usize::from(change.by == FIRST_DEVICE);
                let whose = if *proof { change.by } else { other };
                Action::Epoch {
                    key: vault_key(*key).id().clone(),
                    proof: vault_key(*key).proof(self.id(whose)),
                }
            }
            Act::Unknown => Action::Unknown,
        }
    }

    pub fn holder(&self, signer: Signer) -> &'static Holder {
        self.holders[signer]
    }

    pub fn id(&self, signer: Signer) -> &'static DeviceId {
        let holder = self.holders[signer];
        match self.history.is_kit(signer) {
            true => &holder.kit,
            false => &holder.device,
        }
    }

    pub fn signer(&self, id: &DeviceId) -> Option<Signer> {
        self.history.signers().find(|signer| self.id(*signer) == id)
    }

    pub fn op_id(&self, place: usize) -> OpId {
        self.entries[place].id.clone()
    }

    pub fn time(&self, place: usize) -> i64 {
        self.entries[place].op.at
    }

    pub fn op(&self, place: usize) -> &Op {
        &self.entries[place].op
    }

    pub fn heads(&self, changes: Set) -> Heads {
        changes.iter().map(|change| self.op_id(change)).collect()
    }

    /// The place of a change in the history.
    pub fn place(&self, id: &OpId) -> Option<usize> {
        self.places.get(id).copied()
    }

    /// All of them have to be a part of the history.
    pub fn places<'a>(&self, ids: impl IntoIterator<Item = &'a OpId>) -> Set {
        let ids = ids.into_iter();
        ids.map(|id| self.place(id).expect("a change of this history"))
            .collect()
    }

    pub fn logs(&self, changes: Set) -> Logs {
        let mut logs = Logs::new();
        for entry in changes.iter().map(|change| &self.entries[change]) {
            let log = logs.entry(entry.op.dev.clone()).or_default();
            log.push(entry.clone());
        }
        logs
    }

    /// The change as it arrives.
    pub fn signed(&self, place: usize) -> Signed {
        let change = self.history.change(place);
        let secret = &self.holders[change.by].secret;
        let signed = Signed::new(&start().vault, secret, self.op(place));
        match change.broken {
            true => self.break_signature(signed, place),
            false => signed,
        }
    }

    /// The right text with the signature of somebody else.
    pub fn forged(&self, place: usize) -> Signed {
        let author = self.holders[self.history.change(place).by];
        let others = self.holders.iter();
        let other = others.rev().find(|other| other.device != author.device);
        let other = other.expect("the first device and the first kit");
        Signed::new(&start().vault, &other.secret, self.op(place))
    }

    fn break_signature(&self, right: Signed, place: usize) -> Signed {
        let author = self.holders[self.history.change(place).by];
        match place % WAYS_TO_BREAK {
            0 | 1 => right,
            2 => self.forged(place),
            3 => {
                let other_brain = VaultId::of(b"another brain");
                Signed::new(&other_brain, &author.secret, self.op(place))
            }
            4 => {
                let digit = if right.sig.starts_with('0') { "1" } else { "0" };
                let sig = format!("{digit}{}", &right.sig[1..]);
                Signed { sig, ..right }
            }
            5 => {
                let half = right.op.len() / 2;
                let op = right.op[..half].to_owned();
                Signed { op, ..right }
            }
            _ => {
                let op = format!("{} ", right.op);
                Signed { op, ..right }
            }
        }
    }
}

/// A broken change is broken in one of these ways, which depends on its place.
const WAYS_TO_BREAK: usize = 7;

/// The first two ways: the signature is right, but the content can't be.
fn break_content(op: &mut Op, place: usize) {
    match (place % WAYS_TO_BREAK, &mut op.action) {
        (0, _) => op.at = MAX_TIME + 1,
        (1, Action::RecoverySet { proof, .. }) => *proof = holder(63).proof.clone(),
        (1, Action::DeviceAdd { key, .. }) => key.age.truncate(100),
        (1, _) => op.at = -1,
        _ => {}
    }
}

/// Something that has nothing to do with members.
fn something_else(place: usize) -> Action {
    let digest = |text: &str| Digest::of(&[0; 32], text.as_bytes());
    let item = ItemId::parse(&format!("{place:024x}")).expect("24 digits");
    match place % 4 {
        0 => Action::ForgetChat {
            chat: ChatId::from_bytes(&[place as u8; 32]),
        },
        1 => Action::Approve {
            item,
            op: OpId::of(b"a change that nobody knows"),
        },
        2 => Action::Forget {
            item,
            blobs: [digest("a content that nobody knows")].into(),
        },
        _ => Action::Put {
            item,
            kind: Kind::Fact,
            parents: Vec::new(),
            body: digest("another content that nobody knows"),
            ok: false,
            hold: false,
        },
    }
}
