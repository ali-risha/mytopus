//! Signed changes: the records everything else is computed from.
//!
//! A change is kept as the exact text that was signed. So nothing depends on how JSON is
//! written, and a change with parts that only a newer Mytopus understands stays intact.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::body::Author;
use crate::ids::{ChatId, DeviceId, Digest, ItemId, KeyId, OpId, VaultId, hex, random_bytes};
use crate::keys::{PublicKey, SecretKey};

/// Version of the record format.
pub const FORMAT: u32 = 1;
/// Largest payload that is accepted.
pub const MAX_PAYLOAD: usize = 1 << 20;
/// Largest number of a change that is accepted. No computer ever makes so many.
const MAX_NUMBER: u64 = 1 << 40;
/// Latest time that is accepted: the end of the year 9999.
pub const MAX_TIME: i64 = 253_402_300_799_999;

/// The last changes of one device or recovery kit that are meant. Normally that is one. There are
/// more if its log has branches, for example because its files were copied.
pub type Heads = BTreeSet<OpId>;

/// What kind of thing an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Something to remember.
    Fact,
    /// The person's own rules for all agents.
    Instruction,
    /// A skill folder.
    Skill,
    /// A tool connection (an MCP server), without its secrets.
    Tool,
    /// A customization file that only one agent understands.
    AgentFile,
    Task,
    /// A note for whoever continues the work.
    Handoff,
    /// An area of the brain and who may see it.
    Space,
    /// Made by a newer Mytopus.
    #[serde(other)]
    Unknown,
}

impl Kind {
    /// Whether a new version waits until the person has seen and approved it.
    pub fn needs_approval(self) -> bool {
        !matches!(self, Kind::Fact | Kind::Task | Kind::Handoff)
    }
}

/// What a change does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum Action {
    /// A new version of an item. The content is stored apart, under its salted hash.
    Put {
        item: ItemId,
        kind: Kind,
        /// The versions this one replaces.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        parents: Vec<OpId>,
        body: Digest,
        /// The person made or approved this version on the signing device.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ok: bool,
        /// Waits for the person although this kind normally does not, because it looks odd.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hold: bool,
    },
    /// Removes an item. Can be undone with a later `put`.
    Delete {
        item: ItemId,
        kind: Kind,
        parents: Vec<OpId>,
        by: Author,
    },
    /// Erases an item for good. Every device deletes the listed contents.
    Forget {
        item: ItemId,
        blobs: BTreeSet<Digest>,
    },
    /// Erases a chat for good.
    ForgetChat {
        chat: ChatId,
    },
    Approve {
        item: ItemId,
        op: OpId,
    },
    Reject {
        item: ItemId,
        op: OpId,
    },
    DeviceAdd {
        key: PublicKey,
        name: String,
    },
    /// Shuts out a device. Of its changes, only `last` and those before them count.
    DeviceRemove {
        device: DeviceId,
        last: Heads,
    },
    /// A new recovery kit. It shuts out the kits in `old`, normally all earlier ones, in the same
    /// way as a device is removed.
    RecoverySet {
        key: PublicKey,
        /// Signature of the new kit over the brain's id, see [`recovery_proof`].
        proof: String,
        old: BTreeMap<DeviceId, Heads>,
    },
    /// The author made a new vault key. Everybody who belongs to the brain gets it.
    Epoch {
        key: KeyId,
        /// Shows that the author really has this key, see [`crate::keys::VaultKey::proof`]. The id
        /// alone is no secret, because the storage sees it.
        proof: String,
    },
    /// Made by a newer Mytopus. Kept, but not understood.
    #[serde(other)]
    Unknown,
}

impl Action {
    /// Changes to who belongs to the brain, as opposed to its content.
    pub fn is_membership(&self) -> bool {
        matches!(
            self,
            Action::DeviceAdd { .. }
                | Action::DeviceRemove { .. }
                | Action::RecoverySet { .. }
                | Action::Epoch { .. }
        )
    }

    /// The item that this is about.
    pub fn item(&self) -> Option<&ItemId> {
        match self {
            Action::Put { item, .. }
            | Action::Delete { item, .. }
            | Action::Forget { item, .. }
            | Action::Approve { item, .. }
            | Action::Reject { item, .. } => Some(item),
            _ => None,
        }
    }

    /// The versions of an item in whose place this comes.
    pub fn replaces(&self) -> &[OpId] {
        match self {
            Action::Put { parents, .. } | Action::Delete { parents, .. } => parents,
            _ => &[],
        }
    }

    /// Whom this shuts out, and the last changes of each of them that still count. Two things can
    /// do that, and nobody else is meant if a kit stands in the place of a device.
    pub fn shuts_out(&self) -> impl Iterator<Item = (&DeviceId, &Heads)> {
        let device = match self {
            Action::DeviceRemove { device, last } => Some((device, last)),
            _ => None,
        };
        let kits = match self {
            Action::RecoverySet { old, .. } => Some(old),
            _ => None,
        };
        device.into_iter().chain(kits.into_iter().flatten())
    }

    /// Whether this does something if a recovery kit has signed it. A kit lets computers in, shuts
    /// them out and makes a new kit. Everything else that it signs is taken in as well, but never
    /// counts. If it was refused, a newer Mytopus that knows more actions would refuse changes that
    /// an older one has taken in, and the two could never agree again.
    pub fn is_for_kits(&self) -> bool {
        matches!(
            self,
            Action::DeviceAdd { .. } | Action::DeviceRemove { .. } | Action::RecoverySet { .. }
        )
    }
}

/// One change as its author wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Op {
    pub v: u32,
    /// The device or the recovery kit that signs it.
    pub dev: DeviceId,
    /// One more than the highest number in `prev`.
    pub seq: u64,
    /// The author's own last changes. Nothing if this is the first one.
    #[serde(default, skip_serializing_if = "Heads::is_empty")]
    pub prev: Heads,
    /// The last changes of others that the author has seen. Those that one of them has seen in its
    /// turn are left out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<DeviceId, Heads>,
    /// Milliseconds since 1970, by the clock of the device.
    pub at: i64,
    #[serde(rename = "do")]
    pub action: Action,
}

impl Op {
    /// Whether the number, the time and the author's own changes can be right, as far as that can
    /// be told without knowing any other change. Once a change is taken in, every computer
    /// calculates with it from then on. So a stolen computer must not be able to give the others
    /// numbers that no calculation can bear.
    fn is_possible(&self) -> bool {
        (0..=MAX_TIME).contains(&self.at)
            && (1..=MAX_NUMBER).contains(&self.seq)
            && (self.seq == 1) == self.prev.is_empty()
            && self.seen.get(&self.dev).is_none_or(Heads::is_empty)
    }

    /// The text that is signed and stored.
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).expect("a change can always be written as JSON")
    }

    /// All changes that this one names, each with the signer under whose id it stands.
    pub fn names(&self) -> impl Iterator<Item = (&DeviceId, &OpId)> {
        let own = std::iter::once((&self.dev, &self.prev));
        let named = own.chain(&self.seen).chain(self.action.shuts_out());
        named.flat_map(|(signer, heads)| heads.iter().map(move |id| (signer, id)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OpError {
    #[error("the change is not readable")]
    Malformed,
    #[error("the change was made by a newer version of Mytopus")]
    Newer,
    #[error("the signature is not valid")]
    BadSignature,
}

/// A change together with its signature. This is what is stored and sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub op: String,
    pub sig: String,
}

pub(crate) fn message(purpose: &str, vault: &str, payload: &str) -> Vec<u8> {
    [purpose.as_bytes(), vault.as_bytes(), payload.as_bytes()].join(&0)
}

/// A recovery kit signs the id of its brain. Whoever recovers with the kit can check that, so
/// nobody can hand them another brain, not even a removed device that knows the kit's public key.
pub fn recovery_proof(vault: &VaultId, kit: &SecretKey) -> String {
    kit.sign(&message("mytopus/recovery/v1", vault.as_str(), ""))
}

pub fn check_recovery_proof(vault: &VaultId, kit: &PublicKey, proof: &str) -> bool {
    kit.verify(&message("mytopus/recovery/v1", vault.as_str(), ""), proof)
}

/// What the author of a change signs.
pub(crate) fn text_to_sign(vault: &VaultId, op: &str) -> Vec<u8> {
    message("mytopus/op/v1", vault.as_str(), op)
}

impl Signed {
    pub fn new(vault: &VaultId, key: &SecretKey, op: &Op) -> Self {
        let text = op.to_text();
        let sig = key.sign(&text_to_sign(vault, &text));
        Self { op: text, sig }
    }

    pub fn id(&self) -> OpId {
        OpId::of(self.op.as_bytes())
    }

    /// Read the content. Does not check the signature.
    pub fn read(&self) -> Result<Op, OpError> {
        #[derive(Deserialize)]
        struct Version {
            v: u32,
        }
        if self.op.len() > MAX_PAYLOAD {
            return Err(OpError::Malformed);
        }
        let version: Version = serde_json::from_str(&self.op).map_err(|_| OpError::Malformed)?;
        if version.v > FORMAT {
            return Err(OpError::Newer);
        }
        let op: Op = serde_json::from_str(&self.op).map_err(|_| OpError::Malformed)?;
        match op.v == FORMAT && op.is_possible() {
            true => Ok(op),
            false => Err(OpError::Malformed),
        }
    }

    /// Who says that they wrote this change. Every format has that, so this also works for a change
    /// that needs a newer Mytopus. Does not check the signature.
    pub fn author(&self) -> Option<DeviceId> {
        #[derive(Deserialize)]
        struct Head {
            dev: DeviceId,
        }
        if self.op.len() > MAX_PAYLOAD {
            return None;
        }
        let head: Head = serde_json::from_str(&self.op).ok()?;
        Some(head.dev)
    }

    pub fn verify(&self, vault: &VaultId, key: &PublicKey) -> bool {
        key.verify(&text_to_sign(vault, &self.op), &self.sig)
    }
}

/// The first record of a brain. Its hash is the brain's id, so nobody can swap the brain for
/// another one without being noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Genesis {
    pub v: u32,
    /// Random, so that two brains never have the same id.
    pub nonce: String,
    pub at: i64,
    /// Public half of the recovery kit.
    pub recovery: PublicKey,
    /// The first device.
    pub device: PublicKey,
    pub name: String,
    /// The first vault key.
    pub key: KeyId,
}

/// The first record with the signatures of the first device and of the recovery kit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedGenesis {
    pub genesis: String,
    pub device_sig: String,
    pub recovery_sig: String,
}

impl SignedGenesis {
    pub fn new(device: &SecretKey, name: &str, recovery: &SecretKey, key: &KeyId, at: i64) -> Self {
        let text = serde_json::to_string(&Genesis {
            v: FORMAT,
            nonce: hex(&random_bytes::<16>()),
            at,
            recovery: recovery.public(),
            device: device.public(),
            name: name.to_owned(),
            key: key.clone(),
        })
        .expect("the first record can always be written as JSON");
        let message = message("mytopus/genesis/v1", "", &text);
        Self {
            device_sig: device.sign(&message),
            recovery_sig: recovery.sign(&message),
            genesis: text,
        }
    }

    pub fn id(&self) -> VaultId {
        VaultId::of(self.genesis.as_bytes())
    }

    /// Read the record and check both signatures.
    pub fn read(&self) -> Result<Genesis, OpError> {
        if self.genesis.len() > MAX_PAYLOAD {
            return Err(OpError::Malformed);
        }
        let genesis: Genesis =
            serde_json::from_str(&self.genesis).map_err(|_| OpError::Malformed)?;
        if genesis.v > FORMAT {
            return Err(OpError::Newer);
        }
        if !(0..=MAX_TIME).contains(&genesis.at) {
            return Err(OpError::Malformed);
        }
        let message = message("mytopus/genesis/v1", "", &self.genesis);
        if !genesis.device.is_valid()
            || !genesis.recovery.is_valid()
            || !genesis.device.verify(&message, &self.device_sig)
            || !genesis.recovery.verify(&message, &self.recovery_sig)
        {
            return Err(OpError::BadSignature);
        }
        Ok(genesis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::VaultKey;

    fn sample(dev: DeviceId) -> Op {
        Op {
            v: FORMAT,
            dev,
            seq: 1,
            prev: Heads::new(),
            seen: BTreeMap::new(),
            at: 1_800_000_000_000,
            action: Action::Delete {
                item: ItemId::random(),
                kind: Kind::Fact,
                parents: vec![],
                by: Author::person(),
            },
        }
    }

    #[test]
    fn sign_read_verify() {
        let key = SecretKey::generate();
        let (vault, other) = (VaultId::of(b"a"), VaultId::of(b"b"));
        let op = sample(key.public().id());
        let signed = Signed::new(&vault, &key, &op);
        assert_eq!(signed.read().unwrap(), op);
        assert!(signed.verify(&vault, &key.public()));
        // Moving a change to another brain, or changing one letter, breaks the signature.
        assert!(!signed.verify(&other, &key.public()));
        let mut changed = signed.clone();
        changed.op = changed.op.replace("1800000000000", "1800000000001");
        assert!(!changed.verify(&vault, &key.public()));
        assert_ne!(changed.id(), signed.id());
    }

    #[test]
    fn strange_payloads() {
        let read = |op: &str| {
            Signed {
                op: op.into(),
                sig: String::new(),
            }
            .read()
        };
        assert_eq!(read(""), Err(OpError::Malformed));
        assert_eq!(read(r#"{"v":2,"anything":[]}"#), Err(OpError::Newer));
        assert_eq!(read(&"[".repeat(100_000)), Err(OpError::Malformed));
        let mut op = sample(SecretKey::generate().public().id());
        let author = |op: String| {
            let sig = String::new();
            Signed { op, sig }.author()
        };
        let newer = format!(r#"{{"v":2,"seq":7,"new":[],"dev":"{}"}}"#, op.dev);
        assert_eq!(author(newer), Some(op.dev.clone()));
        assert_eq!(author(r#"{"v":2,"seq":7}"#.into()), None);
        assert_eq!(author("[".repeat(100_000)), None);
        op.seq = 0;
        assert_eq!(
            read(&serde_json::to_string(&op).unwrap()),
            Err(OpError::Malformed)
        );
        op.seq = 2;
        assert_eq!(
            read(&serde_json::to_string(&op).unwrap()),
            Err(OpError::Malformed)
        );
        // Numbers and times that nobody has honestly, and own changes in the wrong place.
        op.seq = 1;
        let heads = Heads::from([OpId::of(b"another change")]);
        let later = Op {
            seq: 2,
            prev: heads.clone(),
            ..op.clone()
        };
        assert_eq!(
            read(&serde_json::to_string(&later).unwrap()),
            Ok(later.clone())
        );
        let impossible = [
            Op {
                at: i64::MIN,
                ..op.clone()
            },
            Op {
                at: MAX_TIME + 1,
                ..op.clone()
            },
            Op {
                seq: u64::MAX,
                ..later.clone()
            },
            Op {
                seq: 1,
                ..later.clone()
            },
            Op {
                seen: BTreeMap::from([(op.dev.clone(), heads)]),
                ..op.clone()
            },
        ];
        for op in impossible {
            let text = serde_json::to_string(&op).unwrap();
            assert_eq!(read(&text), Err(OpError::Malformed), "{text}");
        }
        // An action of a newer version in the same format is kept as unknown.
        let text = serde_json::to_string(&op)
            .unwrap()
            .replace("\"delete\"", "\"paint\"");
        assert_eq!(read(&text).unwrap().action, Action::Unknown);
        let text = serde_json::to_string(&op)
            .unwrap()
            .replace("\"fact\"", "\"song\"");
        assert!(matches!(
            read(&text).unwrap().action,
            Action::Delete {
                kind: Kind::Unknown,
                ..
            }
        ));
    }

    #[test]
    fn a_change_names_others_in_four_places() {
        let (me, other, kit) = (
            SecretKey::generate().public().id(),
            SecretKey::generate().public().id(),
            SecretKey::generate().public().kit_id(),
        );
        let heads = |text: &str| Heads::from([OpId::of(text.as_bytes())]);
        let new = SecretKey::generate();
        let op = Op {
            seq: 2,
            prev: heads("own"),
            seen: BTreeMap::from([(other.clone(), heads("seen"))]),
            action: Action::RecoverySet {
                key: new.public(),
                proof: String::new(),
                old: BTreeMap::from([(kit.clone(), heads("old"))]),
            },
            ..sample(me.clone())
        };
        let named = |op: &Op| -> Vec<(DeviceId, OpId)> {
            let names = op.names();
            names.map(|(who, id)| (who.clone(), id.clone())).collect()
        };
        let id = |text: &str| OpId::of(text.as_bytes());
        let mut expected = vec![
            (me, id("own")),
            (other.clone(), id("seen")),
            (kit, id("old")),
        ];
        assert_eq!(named(&op), expected);
        let remove = Op {
            action: Action::DeviceRemove {
                device: other.clone(),
                last: heads("last"),
            },
            ..op
        };
        expected[2] = (other, id("last"));
        assert_eq!(named(&remove), expected);
        let text = serde_json::to_string(&remove).unwrap();
        assert!(text.contains(&format!(r#""last":["{}"]"#, id("last"))));
    }

    #[test]
    fn genesis_needs_both_signatures() {
        let (device, recovery) = (SecretKey::generate(), SecretKey::generate());
        let key = VaultKey::generate();
        let signed = SignedGenesis::new(&device, "PC", &recovery, key.id(), 5);
        assert_eq!(signed.read().unwrap().name, "PC");
        let mut forged = signed.clone();
        forged.recovery_sig = forged.device_sig.clone();
        assert_eq!(forged.read(), Err(OpError::BadSignature));
        let again = SignedGenesis::new(&device, "PC", &recovery, key.id(), 5);
        assert_ne!(again.id(), signed.id());
    }
}
