//! Works out which changes from the storage can be used.
//!
//! Whoever had a key of the brain at some time can write a pack with anything in it. So a change is
//! only taken in with the signature of a computer that another change has added, as the next one of
//! this computer, and when everything that its author had seen is here. The others wait. One that
//! can never be right is thrown away, and it must not stop a real one, whatever it claims to be.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ids::{DeviceId, Digest, OpId, VaultId};
use crate::keys::PublicKey;
use crate::op::{Action, Genesis, OpError, Signed};
use crate::state::{Entry, Logs, Membership};
use crate::store::{Ingested, bodies_of};

/// A change that is not taken in yet.
struct Candidate {
    signed: Signed,
    entry: Entry,
    /// Its signature was checked.
    is_real: bool,
}

/// Changes with the same number. A copy of a computer makes its own ones, and anybody can send a
/// copy of a change with another text or signature. The id says nothing about the signature.
type Same = BTreeMap<(OpId, String), Candidate>;

/// What can be used now, and what became of the rest.
pub(crate) struct Taken {
    /// New changes, each one after everything that it needs.
    pub accepted: Vec<(Signed, Entry)>,
    pub report: Ingested,
    /// The contents that belong to the changes that wait.
    pub wanted_later: Vec<Digest>,
}

pub(crate) struct Intake<'a> {
    vault: &'a VaultId,
    genesis: &'a Genesis,
    limits: &'a BTreeMap<DeviceId, u64>,
    /// What was taken in before, and what is accepted now.
    logs: Logs,
    membership: Membership,
    /// The keys of all computers and kits that these changes have added.
    keys: HashMap<DeviceId, PublicKey>,
    /// The other changes, by device and number.
    open: BTreeMap<DeviceId, BTreeMap<u64, Same>>,
    /// Real changes that came too late: another one with the same number counts.
    dead: HashSet<OpId>,
    accepted: Vec<(Signed, Entry)>,
    report: Ingested,
}

fn added_key(action: &Action) -> Option<&PublicKey> {
    match action {
        Action::DeviceAdd { key, .. } | Action::RecoverySet { key, .. } => Some(key),
        _ => None,
    }
}

impl<'a> Intake<'a> {
    pub fn new(
        vault: &'a VaultId,
        genesis: &'a Genesis,
        limits: &'a BTreeMap<DeviceId, u64>,
        logs: Logs,
        membership: Membership,
    ) -> Self {
        let entries = logs.values().flatten();
        // The id of a device is a hash of its key, so a wrong key can't get in here.
        let keys = entries
            .filter_map(|entry| added_key(&entry.op.action))
            .chain([&genesis.device, &genesis.recovery])
            .map(|key| (key.id(), key.clone()))
            .collect();
        Self {
            vault,
            genesis,
            limits,
            logs,
            membership,
            keys,
            open: BTreeMap::new(),
            dead: HashSet::new(),
            accepted: Vec::new(),
            report: Ingested::default(),
        }
    }

    /// Sort these changes. `known` has the signed text of everything that was taken in before.
    pub fn take_in(
        mut self,
        changes: Vec<Signed>,
        known: &BTreeMap<DeviceId, Vec<Signed>>,
    ) -> Taken {
        let mut newer = BTreeMap::new();
        for signed in changes {
            let id = (signed.id(), signed.sig.clone());
            match signed.read() {
                Ok(op) => {
                    let device = self.open.entry(op.dev.clone()).or_default();
                    let same = device.entry(op.seq).or_default();
                    let entry = Entry {
                        id: id.0.clone(),
                        op,
                    };
                    let candidate = Candidate {
                        signed,
                        entry,
                        is_real: false,
                    };
                    same.insert(id, candidate);
                }
                Err(OpError::Newer) => {
                    newer.insert(id, signed);
                }
                Err(_) => self.report.refused += 1,
            }
        }
        self.leave_out_known(known);
        let devices: Vec<DeviceId> = self.open.keys().cloned().collect();
        loop {
            let before = self.accepted.len();
            for device in &devices {
                while self.take_next(device) {}
            }
            if self.accepted.len() == before {
                break;
            }
        }
        self.judge_newer(newer.into_values());
        let wanted_later = self.keep_the_rest();
        self.report.added = self.accepted.len();
        Taken {
            accepted: self.accepted,
            report: self.report,
            wanted_later,
        }
    }

    fn height(&self, device: &DeviceId) -> u64 {
        self.logs.get(device).map_or(0, |log| log.len() as u64)
    }

    /// The last number of a removed device that counts.
    fn cut(&self, device: &DeviceId) -> Option<u64> {
        let limit = self.limits.get(device).copied();
        let cuts = [self.membership.cut(device), limit].into_iter();
        cuts.flatten().min()
    }

    /// Whether the changes of a device are here up to this number, as far as they count.
    fn has(&self, device: &DeviceId, number: u64) -> bool {
        let height = self.height(device);
        height >= number || self.cut(device).is_some_and(|cut| height >= cut)
    }

    /// Changes whose numbers are taken. Only a real signature shows that a device made two
    /// different ones.
    fn leave_out_known(&mut self, known: &BTreeMap<DeviceId, Vec<Signed>>) {
        for (device, log) in known {
            let Some(open) = self.open.get_mut(device) else {
                continue;
            };
            let later = open.split_off(&(log.len() as u64 + 1));
            let taken = std::mem::replace(open, later);
            let Some(key) = self.keys.get(device) else {
                continue;
            };
            for (number, same) in taken {
                let index = usize::try_from(number).ok().and_then(|n| n.checked_sub(1));
                let Some(first) = index.and_then(|index| log.get(index)) else {
                    continue;
                };
                for ((id, _), other) in same {
                    if other.signed == *first {
                        continue;
                    }
                    if !other.signed.verify(self.vault, key) {
                        self.report.refused += 1;
                    } else if id != first.id() {
                        self.report.forked.insert(device.clone());
                        self.dead.insert(id);
                    }
                }
            }
        }
    }

    /// Take in the next change of a device. Returns whether there was one that can be used.
    fn take_next(&mut self, device: &DeviceId) -> bool {
        let number = self.height(device) + 1;
        // The change that adds this device may still be on its way, and a removal can turn out to
        // be void. So neither is a reason to throw anything away here.
        let is_cut = self.cut(device).is_some_and(|cut| number > cut);
        let Some(key) = self.keys.get(device).filter(|_| !is_cut) else {
            return false;
        };
        let Some(open) = self.open.get_mut(device) else {
            return false;
        };
        let Some(mut same) = open.remove(&number) else {
            return false;
        };
        let last = self.logs.get(device).and_then(|log| log.last());
        let last = last.map(|entry| &entry.id);
        same.retain(|(id, _), candidate| {
            if !candidate.is_real && !candidate.signed.verify(self.vault, key) {
                self.report.refused += 1;
                return false;
            }
            candidate.is_real = true;
            let follows = candidate.entry.op.prev.as_ref() == last;
            if !follows {
                self.report.forked.insert(device.clone());
                self.dead.insert(id.clone());
            }
            follows
        });
        let is_ready = |candidate: &Candidate| {
            let mut seen = candidate.entry.op.seen.iter();
            seen.all(|(other, number)| self.has(other, *number))
        };
        // If there are several, all computers that have the same ones choose the same.
        let first = same.iter().find(|(_, candidate)| is_ready(candidate));
        let Some(first) = first.map(|(id, _)| id.clone()) else {
            if !same.is_empty()
                && let Some(open) = self.open.get_mut(device)
            {
                open.insert(number, same);
            }
            return false;
        };
        let Some(Candidate { signed, entry, .. }) = same.remove(&first) else {
            return false;
        };
        for (id, _) in same.into_keys().filter(|(id, _)| *id != entry.id) {
            self.report.forked.insert(device.clone());
            self.dead.insert(id);
        }
        self.accept(signed, entry);
        true
    }

    fn accept(&mut self, signed: Signed, entry: Entry) {
        if let Some(key) = added_key(&entry.op.action) {
            self.keys.insert(key.id(), key.clone());
        }
        let log = self.logs.entry(entry.op.dev.clone()).or_default();
        log.push(entry.clone());
        if entry.op.action.is_membership() {
            self.membership = Membership::compute(self.genesis, &self.logs);
        }
        self.accepted.push((signed, entry));
    }

    /// Changes that only a newer Mytopus understands. The number and the signature show whether
    /// they count at all. If they do, this computer can't go on without them.
    fn judge_newer(&mut self, newer: impl Iterator<Item = Signed>) {
        for signed in newer {
            let Some((device, number)) = signed.author() else {
                self.report.refused += 1;
                continue;
            };
            let cut = self.cut(&device).filter(|cut| number > *cut);
            match self.keys.get(&device) {
                None => {
                    self.report.missing.insert(device);
                    self.report.left.ops.push(signed);
                }
                Some(key) if !signed.verify(self.vault, key) => self.report.refused += 1,
                Some(_) if number <= self.height(&device) => {
                    self.report.forked.insert(device);
                }
                Some(_) => {
                    if let Some(cut) = cut {
                        self.report.cut.insert(device, cut);
                    } else {
                        self.report.newer = true;
                        self.report.left.ops.push(signed);
                    }
                }
            }
        }
    }

    /// Changes that have to wait, without the ones that will never be of use. Returns the contents
    /// that they need.
    fn keep_the_rest(&mut self) -> Vec<Digest> {
        let mut wanted = Vec::new();
        for (device, mut changes) in std::mem::take(&mut self.open) {
            if let Some(cut) = self.cut(&device)
                && !changes.split_off(&cut.saturating_add(1)).is_empty()
            {
                self.report.cut.insert(device.clone(), cut);
            }
            let key = self.keys.get(&device);
            for same in changes.values_mut() {
                same.retain(|(id, _), candidate| {
                    let is_wrong = |key| !candidate.signed.verify(self.vault, key);
                    if !candidate.is_real && key.is_some_and(is_wrong) {
                        self.report.refused += 1;
                        return false;
                    }
                    let prev = candidate.entry.op.prev.as_ref();
                    let is_dead = prev.is_some_and(|prev| self.dead.contains(prev));
                    if is_dead {
                        self.report.forked.insert(device.clone());
                        self.dead.insert(id.clone());
                    }
                    !is_dead
                });
            }
            changes.retain(|_, same| !same.is_empty());
            let Some((first, same)) = changes.first_key_value() else {
                continue;
            };
            if *first != self.height(&device) + 1 || key.is_none() {
                self.report.missing.insert(device.clone());
            }
            let seen = same.values().flat_map(|c| &c.entry.op.seen);
            let missing = seen.filter(|(other, number)| !self.has(other, **number));
            let missing: Vec<DeviceId> = missing.map(|(other, _)| other.clone()).collect();
            self.report.missing.extend(missing);
            for candidate in changes.into_values().flat_map(BTreeMap::into_values) {
                wanted.extend(bodies_of(std::iter::once(&candidate.entry)));
                self.report.left.ops.push(candidate.signed);
            }
        }
        wanted
    }
}
