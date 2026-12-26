//! Several computers with the real `sync`, and a storage that fails or is out of date now and then.
//!
//! After every step, the reference says who belongs, and real keys are tried on real files.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use mytopus_core::ids::{DeviceId, KeyId, OpId};
use mytopus_core::items::Who;
use mytopus_core::keychain::in_file;
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::Action;
use mytopus_core::pack::Pack;
use mytopus_core::remote::{Remote, RemoteError, RemoteFile};
use mytopus_core::ring::parse_wrapped_name;
use mytopus_core::setup::{self, Answers, Recovery, SetupError, remove_computer, replace_kit};
use mytopus_core::state::Entry;
use mytopus_core::store::Store;
use mytopus_core::sync::{Report, SyncError, sync};

use super::common::{Computer, Memory};
use super::compare::{Check, same};
use super::histories::Dice;
use super::reference::{Act, Brain, Change, FIRST_DEVICE, FIRST_KIT, History, Signer};
use super::seeds;
use super::set::Set;

/// A storage that can show an earlier list of its files, and remembers what was written.
#[derive(Default)]
struct Storage {
    memory: Memory,
    old_list: Mutex<Option<Vec<RemoteFile>>>,
    written: Mutex<Vec<String>>,
}

impl Remote for Storage {
    fn describe(&self) -> String {
        self.memory.describe()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        let new = self.memory.list(prefix)?;
        let old = self.old_list.lock().unwrap();
        let old = old.as_ref().map(|files| {
            let files = files.iter().filter(|file| file.name.starts_with(prefix));
            files.cloned().collect()
        });
        Ok(old.unwrap_or(new))
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        self.memory.get(name, max)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        self.memory.put_new(name, data)?;
        self.written.lock().unwrap().push(name.to_owned());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        self.memory.delete(name)
    }
}

/// Everything that is signed on any of the computers, as a history for the reference.
struct Truth {
    history: History,
    signers: BTreeMap<DeviceId, Signer>,
    /// The same signers by the names that their wrapped vault keys have in the storage. For a kit,
    /// that is another id than the one it signs with.
    holders: BTreeMap<DeviceId, Signer>,
    places: BTreeMap<OpId, usize>,
    /// The vault keys of all computers. First comes the one from the genesis record.
    keys: Vec<VaultKey>,
}

impl Truth {
    fn new(first: &Computer) -> Self {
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
    fn learn(&mut self, computer: &Computer) {
        for key in computer.opened.ring.keys() {
            if self.number(key.id()).is_none() {
                self.keys.push(key.clone());
            }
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

    fn number(&self, key: &KeyId) -> Option<usize> {
        self.keys.iter().position(|known| known.id() == key)
    }

    fn set<'a>(&self, ids: impl IntoIterator<Item = &'a OpId>) -> Set {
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

    /// What a computer knows.
    fn brain_of(&self, store: &Store) -> Brain<'_> {
        Brain::of(
            &self.history,
            self.set(store.entries().map(|entry| &entry.id)),
        )
    }

    /// Once everybody has heard of everything.
    fn brain(&self) -> Brain<'_> {
        Brain::of(&self.history, self.history.all())
    }

    /// Whether anybody has ever shut out this one, no matter if that holds.
    fn was_shut_out(&self, signer: Signer) -> bool {
        let mut all = self.history.all().iter();
        all.any(|change| self.history.names_signer(change, signer))
    }

    /// Open a pack, and say which key fits.
    fn open(&self, store: &Store, data: &[u8]) -> Result<(usize, Pack), String> {
        let mut keys = self.keys.iter().enumerate();
        let opened = keys.find_map(|(number, key)| {
            let pack = Pack::open(store.vault(), std::iter::once(key), data);
            Some((number, pack.ok()?))
        });
        opened.ok_or_else(|| "nobody can open it".to_owned())
    }
}

fn is_out(brain: &Brain, signer: Signer) -> bool {
    brain.knows(signer) && !brain.belongs(signer)
}

struct Office {
    storage: Storage,
    computers: Vec<Computer>,
    /// Those that have no network for a while.
    offline: BTreeSet<usize>,
    kits: Vec<SecretKey>,
    truth: Truth,
    /// Lists of files from earlier.
    lists: Vec<Vec<RemoteFile>>,
    /// Every text that somebody saved, and the change that did it.
    saved: Vec<(String, usize)>,
    names: usize,
    /// How often something happened that is worth a look.
    counts: BTreeMap<&'static str, usize>,
}

impl Office {
    fn new() -> Self {
        let (first, kit) = Computer::first("A");
        let truth = Truth::new(&first);
        let mut office = Self {
            storage: Storage::default(),
            computers: vec![first],
            offline: BTreeSet::new(),
            kits: vec![kit],
            truth,
            // A cloud drive that is not ready yet can look empty.
            lists: vec![Vec::new()],
            saved: Vec::new(),
            names: 0,
            counts: BTreeMap::new(),
        };
        office.sync(0).expect("a new brain");
        office
    }

    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    fn name(&mut self, what: &str) -> String {
        self.names += 1;
        format!("{what}{}", self.names)
    }

    fn store(&self, computer: usize) -> &Store {
        &self.computers[computer].opened.store
    }

    fn signer(&self, computer: usize) -> Signer {
        self.truth.signers[self.store(computer).me()]
    }

    /// Whom a store sees in the brain. The ids are new each time, but this order is not, so that a
    /// seed leads to nearly the same steps again.
    fn active(&self, store: &Store) -> Vec<DeviceId> {
        let active = store.state().membership.active();
        let mut active: Vec<_> = active.map(|(id, _)| id.clone()).collect();
        active.sort_by_key(|id| self.truth.signers.get(id));
        active
    }

    /// Whether a computer thinks that it is a part of the brain.
    fn is_in(&self, computer: usize) -> bool {
        let store = self.store(computer);
        store.state().membership.belongs(store.me())
    }

    fn sync(&mut self, computer: usize) -> Result<Report, String> {
        let result = self.try_sync(computer)?;
        result.map_err(|e| format!("sync of computer {computer}: {e}"))
    }

    /// Fails if something is not as it should be, also after a problem with the storage.
    fn try_sync(&mut self, computer: usize) -> Result<Result<Report, SyncError>, String> {
        let opened = &mut self.computers[computer].opened;
        let result = sync(&mut opened.store, &mut opened.ring, &self.storage);
        self.check(computer)?;
        self.lists.extend(self.storage.memory.list(""));
        Ok(result)
    }

    /// The storage stops in the middle, or shows a list from earlier.
    fn sync_with_problems(&mut self, computer: usize, dice: &mut Dice) -> Check {
        if dice.chance(50) {
            self.storage.memory.fail_after(1 + dice.below(25) as u64);
        } else {
            let old = self.lists[dice.below(self.lists.len())].clone();
            *self.storage.old_list.lock().unwrap() = Some(old);
        }
        // An error is fine here.
        let checked = self.try_sync(computer).map(|_| ());
        self.storage.memory.fail_after(0);
        *self.storage.old_list.lock().unwrap() = None;
        self.count("exchange with problems");
        checked
    }

    // What has to be true after every step

    /// Compare what a computer thinks with the reference, and look at every file that it has
    /// written since the last time.
    fn check(&mut self, computer: usize) -> Check {
        self.truth.learn(&self.computers[computer]);
        let opened = &self.computers[computer].opened;
        let (store, truth) = (&opened.store, &self.truth);
        let membership = &store.state().membership;
        let brain = truth.brain_of(store);
        for (id, signer) in &truth.signers {
            let name = truth.history.signer_name(*signer);
            let belongs = brain.belongs(*signer);
            same(format!("{name} belongs"), membership.belongs(id), belongs)?;
            let contested = brain.is_contested(*signer);
            same(
                format!("{name} is contested"),
                membership.is_contested(id),
                contested,
            )?;
        }
        let counted = truth.set(store.counted().map(|entry| &entry.id));
        same("what counts", counted, brain.counting())?;
        let current = opened.ring.current(membership).map(VaultKey::id);
        if let Some(key) = current.and_then(|id| truth.number(id)) {
            same("the current key is clean", brain.is_clean(key), true)?;
        }
        let written = std::mem::take(&mut *self.storage.written.lock().unwrap());
        for name in &written {
            self.check_file(computer, &brain, name)
                .map_err(|e| format!("computer {computer} has written {name}: {e}"))?;
        }
        self.check_clean_keys()
    }

    fn check_file(&self, writer: usize, brain: &Brain, name: &str) -> Check {
        if let Some((_, holder)) = name.strip_prefix("keys/").and_then(parse_wrapped_name) {
            // "And to nobody else."
            let belongs = brain.belongs(self.truth.holders[&holder]);
            return same("a key only for those who belong", belongs, true);
        }
        let data = self.storage.memory.files.lock().unwrap().get(name).cloned();
        let Some(data) = data.filter(|_| name.starts_with("packs/")) else {
            // Not a pack, or already deleted again.
            return Ok(());
        };
        let store = self.store(writer);
        let (key, pack) = self.truth.open(store, &data)?;
        if !brain.belongs(self.signer(writer)) || !brain.is_clean(key) {
            // Only news about members, with what their authors had seen. No contents.
            same("contents that others can read", pack.blobs.len(), 0)?;
            let ids: Vec<OpId> = pack.ops.iter().map(|signed| signed.id()).collect();
            let history = &self.truth.history;
            let news = history.all().iter();
            let news = news.filter(|change| history.change(*change).act != Act::Save);
            let news = history.with_past(news.collect());
            let others = self.truth.set(&ids).without(news);
            return same("changes that are no news", others, Set::EMPTY);
        }
        for other in 0..self.computers.len() {
            if is_out(brain, self.signer(other)) {
                let opened = Pack::open(store.vault(), self.keys_of(other).iter(), &data);
                same(
                    format!("{other} is out and opens it"),
                    opened.is_ok(),
                    false,
                )?;
            }
        }
        Ok(())
    }

    /// The vault keys on the disk of a computer, and those that lie in the storage for it.
    fn keys_of(&self, computer: usize) -> Vec<VaultKey> {
        let opened = &self.computers[computer].opened;
        let mut keys: Vec<VaultKey> = opened.ring.keys().cloned().collect();
        for (name, data) in self.storage.memory.files.lock().unwrap().iter() {
            let wrapped = name.strip_prefix("keys/").and_then(parse_wrapped_name);
            let is_new = |(key, holder): (KeyId, DeviceId)| {
                holder == *opened.store.me() && opened.ring.get(&key).is_none()
            };
            if wrapped.is_some_and(is_new) {
                keys.extend(VaultKey::unwrap(opened.store.key(), data));
            }
        }
        keys
    }

    /// "Clean" means that nobody who is out can have the key. Here it is true for everything that
    /// was signed anywhere, also if it was not sent yet.
    fn check_clean_keys(&self) -> Check {
        let brain = self.truth.brain();
        for computer in 0..self.computers.len() {
            if is_out(&brain, self.signer(computer)) {
                for key in self.keys_of(computer) {
                    let is_clean = self
                        .truth
                        .number(key.id())
                        .is_some_and(|k| brain.is_clean(k));
                    same(
                        format!("{computer} is out and has a clean key"),
                        is_clean,
                        false,
                    )?;
                }
            }
        }
        Ok(())
    }

    // The steps

    fn save(&mut self, computer: usize) {
        let text = self.name("text ");
        self.computers[computer].save(&text);
        self.truth.learn(&self.computers[computer]);
        self.saved.push((text, self.truth.history.len() - 1));
    }

    /// Save and send so often that the computer merges its files in the storage.
    fn work_hard(&mut self, computer: usize) -> Check {
        self.sync(computer)?;
        if self.truth.history.len() > 45 || !self.is_in(computer) {
            return Ok(());
        }
        let before = self.storage.memory.names("packs/").len();
        for _ in 0..45 {
            self.save(computer);
            let opened = &mut self.computers[computer].opened;
            sync(&mut opened.store, &mut opened.ring, &self.storage).map_err(|e| e.to_string())?;
        }
        self.check(computer)?;
        let after = self.storage.memory.names("packs/").len();
        same("files were merged", after < before + 45, true)?;
        self.count("merged files");
        Ok(())
    }

    /// Shut out somebody, or make a new kit.
    fn change_members(&mut self, computer: usize, dice: &mut Dice) -> Check {
        if !self.is_in(computer) {
            return Ok(());
        }
        let mut others = self.active(self.store(computer));
        others.retain(|id| id != self.store(computer).me());
        let opened = &mut self.computers[computer].opened;
        if others.is_empty() || dice.chance(35) {
            let kit = SecretKey::generate();
            replace_kit(&mut opened.store, &opened.ring, &kit).map_err(|e| e.to_string())?;
            self.kits.push(kit);
            self.count("new kit");
        } else {
            let gone = &others[dice.below(others.len())];
            remove_computer(&mut opened.store, gone).map_err(|e| e.to_string())?;
            self.count("removal");
        }
        self.check(computer)
    }

    /// Add a computer with a code.
    fn invite(&mut self, computer: usize) -> Check {
        self.sync(computer)?;
        if !self.is_in(computer) {
            return Ok(());
        }
        let name = self.name("I");
        let before = self.storage.memory.names("");
        let new = self.computers[computer].invite(&self.storage.memory, &name);
        let written = self.storage.memory.names("").into_iter();
        let written = written.filter(|name| !before.contains(name));
        self.storage.written.lock().unwrap().extend(written);
        self.check(computer)?;
        self.computers.push(new);
        self.count("invitation");
        self.sync(self.computers.len() - 1).map(|_| ())
    }

    /// Restore the brain on a new computer. The person says that some of the others are lost, and that
    /// some were shut out by mistake.
    fn restore(&mut self, dice: &mut Dice) -> Check {
        let name = self.name("R");
        let kit = &self.kits[dice.below(self.kits.len())];
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let mut recovery = match Recovery::open(dir.path(), &*keychain, &self.storage, kit) {
            Ok(recovery) => recovery,
            // It was replaced, or nobody has heard of it yet.
            Err(SetupError::WrongKit | SetupError::Sync(SyncError::Incomplete)) => {
                self.count("kit that does not work");
                return Ok(());
            }
            Err(e) => return Err(format!("opening the brain with a kit: {e}")),
        };
        let before = self.truth.brain_of(recovery.store().ok_or("no store")?);
        let (known, members) = (before.here(), before.members());
        let counting = before.counting();
        let mut answers = self.answers(&recovery, members, &name, dice);
        if dice.chance(25) {
            self.storage.memory.fail_after(1 + dice.below(25) as u64);
            let first_try = recovery.finish(&*keychain, &self.storage, &answers);
            let has_failed = matches!(first_try, Err(SetupError::Sync(_)));
            self.storage.memory.fail_after(0);
            if has_failed {
                self.count("restore that fails at first");
                if dice.chance(50) {
                    answers = self.answers(&recovery, members, &name, dice);
                }
            }
        }
        let preview = recovery.preview(&answers);
        let result = recovery.finish(&*keychain, &self.storage, &answers);
        let result = result.map(|_| ());
        drop(recovery);
        let signers = |ids: &BTreeSet<DeviceId>| -> Set {
            let signers = ids.iter().map(|id| self.truth.signers[id]);
            signers.collect()
        };
        let back = signers(&answers.back);
        let wanted = members.without(signers(&answers.gone)).or(back);
        match result {
            Ok(()) => {}
            Err(SetupError::Contradiction) => {
                let preview = preview.ok_or("a contradiction without a preview")?;
                let is_as_wanted = |(id, signer): (&DeviceId, &Signer)| {
                    self.truth.history.is_kit(*signer)
                        || preview.belongs(id) == wanted.contains(*signer)
                };
                let is_possible = self.truth.signers.iter().all(is_as_wanted);
                self.count("answers that contradict each other");
                return same("the answers contradict each other", is_possible, false);
            }
            // Somebody would be in whom the person has not seen, for example the new computer from
            // the first try.
            Err(SetupError::Changed) => {
                self.count("restore after which the person has to look again");
                self.storage.written.lock().unwrap().clear();
                return Ok(());
            }
            Err(e) => return Err(format!("restoring with {answers:?}: {e}")),
        }
        let opened = setup::open(dir.path(), &*keychain).map_err(|e| e.to_string())?;
        self.computers.push(Computer {
            opened,
            keychain,
            dir,
        });
        self.count("restored brain");
        if !back.is_empty() {
            self.count("restored brain with somebody who was out");
        }
        let new = self.computers.len() - 1;
        self.check(new)?;

        // "In the end exactly these belong: the devices that belonged and are not lost, those that
        // the person has brought back, and the new one." And "of all who don't stay, nothing begins
        // to count that did not count when the person looked".
        let (history, after) = (&self.truth.history, self.truth.brain_of(self.store(new)));
        let is_device = |signer: &usize| !history.is_kit(*signer);
        let devices = |all: Set| all.iter().filter(is_device).collect::<Set>();
        let expected = devices(wanted).with(self.signer(new));
        same("who belongs now", devices(after.members()), expected)?;
        let more = after.counting().and(known).without(counting);
        let whose: Set = more
            .iter()
            .map(|change| history.change(change).by)
            .collect();
        same("of whom more counts", whose.without(wanted), Set::EMPTY)?;
        if let Some(preview) = preview {
            for (id, signer) in &self.truth.signers {
                let what = format!("the preview of {}", history.signer_name(*signer));
                let is_new = *signer == self.signer(new);
                same(what, is_new || preview.belongs(id), after.belongs(*signer))?;
            }
            for (id, change) in self
                .truth
                .places
                .iter()
                .filter(|(_, c)| known.contains(**c))
            {
                let what = format!("the preview of {}", history.name(*change));
                same(what, preview.counts(id), after.counting().contains(*change))?;
            }
        }
        self.sync(new).map(|_| ())
    }

    /// What the person says in a recovery about those that are shown there. The ids are new each
    /// time, so ask in the order of the signers.
    fn answers(&self, shown: &Recovery, members: Set, name: &str, dice: &mut Dice) -> Answers {
        let mut answers = Answers {
            computer: name.to_owned(),
            ..Answers::default()
        };
        let asked = shown.computers().iter().chain(shown.removed());
        let mut asked: Vec<&DeviceId> = asked.collect();
        asked.sort_by_key(|id| self.truth.signers[*id]);
        for id in asked {
            if members.contains(self.truth.signers[id]) {
                if dice.chance(25) {
                    answers.gone.insert(id.clone());
                }
            } else if dice.chance(30) {
                answers.back.insert(id.clone());
            }
        }
        answers
    }

    fn step(&mut self, dice: &mut Dice) -> Check {
        let computer = dice.below(self.computers.len());
        let is_offline = self.offline.contains(&computer);
        let has_room = self.computers.len() < 7;
        match dice.below(100) {
            0..22 if self.is_in(computer) => {
                self.save(computer);
                self.check(computer)
            }
            22..29 => {
                if !self.offline.remove(&computer) {
                    self.offline.insert(computer);
                }
                Ok(())
            }
            29..33 if has_room => {
                let copy = self.computers[computer].copied();
                self.computers.push(copy);
                self.count("copy");
                Ok(())
            }
            33..37 if is_offline => self.change_members(computer, dice),
            _ if is_offline => Ok(()),
            // "The program signs changes about members only right after it has fetched everything,
            // and sends them at once."
            33..45 => {
                self.sync(computer)?;
                self.change_members(computer, dice)?;
                self.sync(computer).map(|_| ())
            }
            45..68 => self.sync(computer).map(|_| ()),
            68..82 => self.sync_with_problems(computer, dice),
            82..92 if has_room => self.invite(computer),
            92..97 if has_room => self.restore(dice),
            97..100 => self.work_hard(computer),
            _ => Ok(()),
        }
    }

    // What has to be true in the end

    /// Everybody is online and exchanges twice. Then all promises have to be true.
    fn settle(&mut self) -> Check {
        for _ in 0..2 {
            for computer in 0..self.computers.len() {
                self.sync(computer)?;
            }
        }
        let (truth, brain) = (&self.truth, self.truth.brain());
        for (text, change) in &self.saved {
            let author = truth.history.change(*change).by;
            if brain.belongs(author) && !truth.was_shut_out(author) {
                same(
                    format!("{text} counts"),
                    brain.counting().contains(*change),
                    true,
                )?;
            }
        }
        let texts = self.saved.iter();
        let texts = texts.filter(|(_, change)| brain.counting().contains(*change));
        let texts: BTreeSet<String> = texts.map(|(text, _)| text.clone()).collect();
        let all = 0..self.computers.len();
        let (members, others): (Vec<usize>, Vec<usize>) =
            all.partition(|computer| brain.belongs(self.signer(*computer)));
        for computer in &members {
            let what = format!("texts on {computer}");
            same(what, &self.computers[*computer].texts(), &texts)?;
        }
        for computer in &members {
            self.has_everything(*computer)?;
        }
        if let Some(member) = members.first() {
            self.check_wrapped_keys()?;
            self.check_kits(&texts)?;
            self.check_others(*member, &others)?;
        }
        Ok(())
    }

    /// "A device that belongs gives all such keys that it has to everybody who belongs."
    fn has_everything(&mut self, computer: usize) -> Check {
        let report = self.sync(computer)?;
        let (truth, brain) = (&self.truth, self.truth.brain());
        let store = self.store(computer);
        let mut unreadable = 0;
        for (name, data) in self.storage.memory.files.lock().unwrap().iter() {
            let ring = &self.computers[computer].opened.ring;
            let is_pack = name.starts_with("packs/");
            if is_pack && Pack::open(store.vault(), ring.keys(), data).is_err() {
                // Somebody wrote it who was out, and had not heard of that.
                let (key, _) = truth.open(store, data)?;
                same(format!("{computer} needs {name}"), brain.is_key(key), false)?;
                unreadable += 1;
            }
        }
        same("missing changes", report.missing.len(), 0)?;
        same("missing contents", report.missing_contents, 0)?;
        same("no key", report.no_key, false)?;
        same("too many bad files", report.unreadable > unreadable, false)?;
        if report.unreadable > 0 {
            self.count("member with a file that it can never open");
        }
        Ok(())
    }

    /// "The wrapped keys of somebody who is out are deleted from the storage, but not if it is
    /// contested."
    fn check_wrapped_keys(&self) -> Check {
        let brain = self.truth.brain();
        for name in self.storage.memory.names("keys/") {
            let wrapped = name.strip_prefix("keys/").and_then(parse_wrapped_name);
            let (_, holder) = wrapped.ok_or("a name of no wrapped key")?;
            let signer = self.truth.holders[&holder];
            let stays = brain.belongs(signer) || brain.is_contested(signer);
            same(format!("{name} is still needed"), stays, true)?;
        }
        Ok(())
    }

    /// Whoever has lost all computers gets everything back with a valid kit, and with no other.
    fn check_kits(&mut self, texts: &BTreeSet<String>) -> Check {
        for kit in self.kits.clone() {
            let signer = self.truth.signers[&kit.public().kit_id()];
            let is_valid = self.truth.brain().belongs(signer);
            let dir = tempfile::tempdir().unwrap();
            let recovery = Recovery::open(dir.path(), &*in_file(dir.path()), &self.storage, &kit);
            same("the kit opens the brain", recovery.is_ok(), is_valid)?;
            let Ok(recovery) = recovery else {
                continue;
            };
            let views = recovery.store().ok_or("no store")?.views(&Who::Person);
            let found: BTreeSet<String> = views.iter().map(|view| view.body.text.clone()).collect();
            same("texts for whoever has the kit", &found, texts)?;
            same("missing changes for the kit", recovery.missing().len(), 0)?;
            self.count("valid kit that opens everything");
            if recovery.is_incomplete() {
                self.count("valid kit that opens everything, but says that something is missing");
            }
        }
        Ok(())
    }

    /// Whoever is out has heard of it, or can't read what the others write now.
    fn check_others(&mut self, member: usize, others: &[usize]) -> Check {
        let opened = &self.computers[member].opened;
        let current = opened.ring.current(&opened.store.state().membership);
        let current = current.ok_or("no key for new files")?.id().clone();
        for computer in others {
            let has_heard = self.sync(*computer)?.removed;
            let ring = &self.computers[*computer].opened.ring;
            let is_fine = has_heard || ring.get(&current).is_none();
            same(format!("{computer} has heard or can't read"), is_fine, true)?;
            self.count(match has_heard {
                true => "somebody out who has heard of it",
                false => "somebody out who has not heard of it",
            });
        }
        Ok(())
    }
}

#[test]
fn real_computers_keep_what_the_rules_promise() {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for seed in seeds().step_by(50) {
        let mut dice = Dice::new(seed as u64);
        let mut office = Office::new();
        let result = (|| {
            for _ in 0..15 + dice.below(35) {
                office.step(&mut dice)?;
                if office.truth.history.len() > 100 {
                    break;
                }
            }
            office.settle()
        })();
        if let Err(problem) = result {
            panic!("seed {seed}: {problem}\n{}", office.truth.history);
        }
        for (what, count) in office.counts {
            *counts.entry(what).or_default() += count;
        }
    }
    println!("{counts:?}");
}
