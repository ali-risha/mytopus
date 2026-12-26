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
    /// Changes of this device after number `last` don't count.
    DeviceRemove {
        device: DeviceId,
        last: u64,
    },
    /// A new recovery kit replaces the old one.
    RecoverySet {
        key: PublicKey,
        /// Signature of the new kit over the brain's id, see [`recovery_proof`].
        proof: String,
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
}

/// One change as its author wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Op {
    pub v: u32,
    pub dev: DeviceId,
    /// 1, 2, 3... for each device.
    pub seq: u64,
    /// The device's previous change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev: Option<OpId>,
    /// Highest number seen from every other device.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<DeviceId, u64>,
    /// Milliseconds since 1970, by the clock of the device.
    pub at: i64,
    #[serde(rename = "do")]
    pub action: Action,
}

impl Op {
    /// Whether the numbers and the time can be right. Once a change is taken in, every computer
    /// calculates with them from then on. So a stolen computer must not be able to give the others
    /// numbers that no calculation can bear.
    fn is_possible(&self) -> bool {
        let seen = |device: &DeviceId| self.seen.get(device).copied().unwrap_or(0);
        let last_was_seen = match &self.action {
            Action::DeviceRemove { device, last } if *device == self.dev => *last < self.seq,
            Action::DeviceRemove { device, last } => *last <= seen(device),
            _ => true,
        };
        last_was_seen
            && (0..=MAX_TIME).contains(&self.at)
            && self.seq <= MAX_NUMBER
            && self.seen.values().all(|number| *number <= MAX_NUMBER)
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

impl Signed {
    pub fn new(vault: &VaultId, key: &SecretKey, op: &Op) -> Self {
        let text = serde_json::to_string(op).expect("a change can always be written as JSON");
        let sig = key.sign(&message("mytopus/op/v1", vault.as_str(), &text));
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
        if op.v != FORMAT || op.seq == 0 || (op.seq == 1) != op.prev.is_none() || !op.is_possible()
        {
            return Err(OpError::Malformed);
        }
        Ok(op)
    }

    /// Which device says that it wrote this change, and the number. Every format has these two, so
    /// this also works for a change that needs a newer Mytopus. Does not check the signature.
    pub fn author(&self) -> Option<(DeviceId, u64)> {
        #[derive(Deserialize)]
        struct Head {
            dev: DeviceId,
            seq: u64,
        }
        if self.op.len() > MAX_PAYLOAD {
            return None;
        }
        let head: Head = serde_json::from_str(&self.op).ok()?;
        Some((head.dev, head.seq))
    }

    pub fn verify(&self, vault: &VaultId, key: &PublicKey) -> bool {
        key.verify(
            &message("mytopus/op/v1", vault.as_str(), &self.op),
            &self.sig,
        )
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
            prev: None,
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
        assert_eq!(author(newer), Some((op.dev.clone(), 7)));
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
        // Numbers and times that nobody has honestly.
        op.seq = 1;
        let other = SecretKey::generate().public().id();
        let remove = |device: &DeviceId, last| Action::DeviceRemove {
            device: device.clone(),
            last,
        };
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
                seen: BTreeMap::from([(other.clone(), u64::MAX)]),
                ..op.clone()
            },
            Op {
                action: remove(&other, 4),
                seen: BTreeMap::from([(other.clone(), 3)]),
                ..op.clone()
            },
            Op {
                action: remove(&op.dev, 1),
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
