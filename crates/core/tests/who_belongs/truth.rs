//! Everything that is signed on any real computer, as a history for the reference.

use std::collections::BTreeMap;

use mytopus_core::ids::{DeviceId, KeyId, OpId};
use mytopus_core::keys::VaultKey;
use mytopus_core::op::Action;
use mytopus_core::pack::Pack;
use mytopus_core::state::Entry;
use mytopus_core::store::Store;

use super::common::Computer;
use super::reference::{Act, Brain, Change, FIRST_DEVICE, FIRST_KIT, History, Signer};
use super::set::Set;

pub struct Truth {
    pub history: History,
    pub signers: BTreeMap<DeviceId, Signer>,
    /// The same signers by the names that their wrapped vault keys have in the storage. For a kit,
    /// that is another id than the one it signs with.
    pub holders: BTreeMap<DeviceId, Signer>,
    pub places: BTreeMap<OpId, usize>,
    /// The vault keys of all computers. First comes the one from the genesis record.
    pub keys: Vec<VaultKey>,
}

impl Truth {
    pub fn new(first: &Computer) -> Self {
        let genesis = first.opened.store.genesis();
        let key = first.opened.ring.get(&genesis.key);
        let signers = [
            (genesis.device.id(), FIRST_DEVICE),
            (genesis.recovery.kit_id(), FIRST_KIT),
        ];
        let holders = [
            (genesis.device.id(), FIRST_DEVICE),
            (genesis.recovery.id(), FIRST_KIT),
        ];
        Self {
            history: History::new("A", "K0"),
            signers: BTreeMap::from(signers),
            holders: BTreeMap::from(holders),
            places: BTreeMap::new(),
            keys: vec![key.expect("the first key").clone()],
        }
    }

    /// Hear of everything that is on a computer.
    pub fn learn(&mut self, computer: &Computer) {
        for key in computer.opened.ring.keys() {
            self.learn_key(key);
        }
        let entries = computer.opened.store.entries();
        let mut open: Vec<&Entry> = entries
            .filter(|e| !self.places.contains_key(&e.id))
            .collect();
        while !open.is_empty() {
            let count = open.len();
            open.retain(|entry| {
                let is_ready = entry.op.names().all(|(_, id)| self.places.contains_key(id));
                if is_ready {
                    self.add(entry);
                }
                !is_ready
            });
            assert!(open.len() < count, "a change that names something unknown");
        }
    }

    pub fn learn_key(&mut self, key: &VaultKey) {
        if self.number(key.id()).is_none() {
            self.keys.push(key.clone());
        }
    }

    pub fn number(&self, key: &KeyId) -> Option<usize> {
        self.keys.iter().position(|known| known.id() == key)
    }

    pub fn set<'a>(&self, ids: impl IntoIterator<Item = &'a OpId>) -> Set {
        ids.into_iter().map(|id| self.places[id]).collect()
    }

    fn add(&mut self, Entry { id, op }: &Entry) {
        let act = match &op.action {
            Action::DeviceAdd { key, name } => {
                let new = |history: &mut History| history.device(name);
                let device = self.signer(key.id(), new);
                self.holders.insert(key.id(), device);
                Act::Add(device)
            }
            Action::RecoverySet { key, old, .. } => {
                let new = |history: &mut History| history.kit("K");
                let kit = self.signer(key.kit_id(), new);
                self.holders.insert(key.id(), kit);
                let old = old.iter();
                let old = old.map(|(who, last)| (self.signers[who], self.set(last)));
                let old = old.collect();
                Act::NewKit { kit, old }
            }
            Action::DeviceRemove { device, last } => Act::Remove {
                who: self.signers[device],
                last: self.set(last),
            },
            Action::Epoch { key, proof } => {
                let key = self.number(key).expect("somebody has made this key");
                let proof = self.keys[key].proof(&op.dev) == *proof;
                Act::NewKey { key, proof }
            }
            _ => Act::Save,
        };
        let change = Change {
            by: self.signers[&op.dev],
            number: op.seq,
            prev: self.set(&op.prev),
            seen: self.set(op.seen.values().flatten()),
            act,
            at: op.at,
            broken: false,
        };
        let place = self.history.push(change);
        assert!(!self.history.is_refused(place));
        self.history.is_written(place, op.at, id.as_str());
        self.places.insert(id.clone(), place);
    }

    fn signer(&mut self, id: DeviceId, new: impl FnOnce(&mut History) -> Signer) -> Signer {
        let known = self.signers.get(&id).copied();
        let signer = known.unwrap_or_else(|| new(&mut self.history));
        self.signers.insert(id, signer);
        signer
    }

    pub fn changes_on(&self, store: &Store) -> Set {
        self.set(store.entries().map(|entry| &entry.id))
    }

    /// What a computer knows.
    pub fn brain_of(&self, store: &Store) -> Brain<'_> {
        Brain::of(&self.history, self.changes_on(store))
    }

    /// Once everybody has heard of everything.
    pub fn brain(&self) -> Brain<'_> {
        Brain::of(&self.history, self.history.all())
    }

    /// Whether anybody has ever shut out this one, no matter if that holds.
    pub fn was_shut_out(&self, signer: Signer) -> bool {
        let mut all = self.history.all().iter();
        all.any(|change| self.history.names_signer(change, signer))
    }

    /// Open a pack, and say which key fits.
    pub fn open(&self, store: &Store, data: &[u8]) -> Result<(usize, Pack), String> {
        let mut keys = self.keys.iter().enumerate();
        let opened = keys.find_map(|(number, key)| {
            let pack = Pack::open(store.vault(), std::iter::once(key), data);
            Some((number, pack.ok()?))
        });
        opened.ok_or_else(|| "nobody can open it".to_owned())
    }
}
