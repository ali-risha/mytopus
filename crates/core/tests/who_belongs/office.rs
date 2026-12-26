//! Several computers with the real `sync`, and what a person does with them.
//!
//! After every exchange, the reference says who belongs, and real keys are tried on real files.

use std::collections::{BTreeMap, BTreeSet};

use mytopus_core::ids::{DeviceId, KeyId, OpId};
use mytopus_core::keychain::in_file;
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::Action;
use mytopus_core::pack::Pack;
use mytopus_core::remote::{Remote, RemoteFile};
use mytopus_core::ring::parse_wrapped_name;
use mytopus_core::setup::{
    self, Answers, Opened, Recovery, SetupError, keep_keys_of, kit_fits, remove_computer,
    replace_kit,
};
use mytopus_core::store::Store;
use mytopus_core::sync::{Report, SyncError, sync};

use super::common::Computer;
use super::compare::{Check, same};
use super::histories::Dice;
use super::library::{Item, Library, Reader, on_disk};
use super::reference::{Act, Brain, Signer};
use super::set::Set;
use super::storage::{Storage, Written};
use super::truth::Truth;

pub type Exchanged = Result<(), SyncError>;

fn is_out(brain: &Brain, signer: Signer) -> bool {
    brain.knows(signer) && !brain.belongs(signer)
}

pub struct Office {
    pub storage: Storage,
    pub computers: Vec<Computer>,
    /// Those that have no network for a while.
    offline: BTreeSet<usize>,
    /// Those that nobody can ever use again.
    pub broken: BTreeSet<usize>,
    pub kits: Vec<SecretKey>,
    /// Computers that a kit has let in again, and the changes for that.
    let_in: Vec<(usize, Set)>,
    pub truth: Truth,
    pub library: Library,
    /// Lists of files from earlier.
    lists: Vec<Vec<RemoteFile>>,
    /// Every text that somebody saved, and the change that did it.
    pub saved: Vec<(String, usize)>,
    names: usize,
    /// How often something happened that is worth a look.
    pub counts: BTreeMap<&'static str, usize>,
    /// The first time for each thing that is not as good as it could be.
    pub examples: BTreeMap<&'static str, String>,
}

impl Office {
    pub fn new() -> Self {
        let (first, kit) = Computer::first("A");
        let truth = Truth::new(&first);
        let mut office = Self {
            storage: Storage::default(),
            computers: vec![first],
            offline: BTreeSet::new(),
            broken: BTreeSet::new(),
            kits: vec![kit],
            let_in: Vec::new(),
            truth,
            library: Library::default(),
            // A cloud drive that is not ready yet can look empty.
            lists: vec![Vec::new()],
            saved: Vec::new(),
            names: 0,
            counts: BTreeMap::new(),
            examples: BTreeMap::new(),
        };
        office.sync(0).expect("a new brain");
        office
    }

    pub fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    pub fn example(&mut self, what: &'static str, example: String) {
        self.count(what);
        self.examples.entry(what).or_insert(example);
    }

    fn name(&mut self, what: &str) -> String {
        self.names += 1;
        format!("{what}{}", self.names)
    }

    pub fn store(&self, computer: usize) -> &Store {
        &self.computers[computer].opened.store
    }

    pub fn signer(&self, computer: usize) -> Signer {
        self.truth.signers[self.store(computer).me()]
    }

    /// The ids are new each time, but this order is not. So a seed leads to nearly the same steps
    /// again.
    fn in_order(&self, mut ids: Vec<DeviceId>) -> Vec<DeviceId> {
        ids.sort_by_key(|id| self.truth.signers.get(id));
        ids
    }

    /// Whether a computer thinks that it is a part of the brain.
    pub fn is_in(&self, computer: usize) -> bool {
        let store = self.store(computer);
        store.state().membership.belongs(store.me())
    }

    pub fn sync(&mut self, computer: usize) -> Result<Report, String> {
        let result = self.try_sync(computer)?;
        result.map_err(|e| format!("sync of computer {computer}: {e}"))
    }

    /// Fails if something is not as it should be, also after a problem with the storage.
    fn try_sync(&mut self, computer: usize) -> Result<Result<Report, SyncError>, String> {
        let result = self.exchange(computer);
        self.check(computer)?;
        self.lists.extend(self.storage.memory.list(""));
        self.look_around();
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

    /// Two computers exchange at the same moment.
    fn sync_at_once(&mut self, computer: usize, guest: usize, calls: usize) -> Check {
        let (result, result_of_guest) = self.exchange_at_once(computer, guest, calls)?;
        self.truth.learn(&self.computers[guest]);
        self.check(computer)?;
        if let Some(result) = result_of_guest {
            self.count("two exchanges at once");
            self.check_as(guest, true)?;
            result.map_err(|e| format!("sync of {guest} during that of {computer}: {e}"))?;
        }
        self.look_around();
        result.map_err(|e| format!("sync of {computer} during that of {guest}: {e}"))
    }

    /// Exchange without looking at what comes of it.
    pub fn exchange(&mut self, computer: usize) -> Result<Report, SyncError> {
        let opened = &mut self.computers[computer].opened;
        sync(&mut opened.store, &mut opened.ring, &self.storage)
    }

    /// All of what the guest does happens after so many calls of the other computer. Returns what
    /// both exchanges come to, and nothing for the guest if there were not that many calls.
    pub fn exchange_at_once(
        &mut self,
        computer: usize,
        guest: usize,
        calls: usize,
    ) -> Result<(Exchanged, Option<Exchanged>), String> {
        // The same computer, but as if another program had opened it.
        let Computer { keychain, dir, .. } = &self.computers[guest];
        let opened = setup::open(dir.path(), &**keychain).map_err(|e| e.to_string())?;
        self.storage.expect(opened, calls);
        let result = self.exchange(computer).map(|_| ());
        let result_of_guest = self.storage.result_of_guest();
        let opened = &mut self.computers[guest].opened;
        let key = opened.store.key().clone();
        opened.store.refresh().map_err(|e| e.to_string())?;
        opened.ring.refresh(&key).map_err(|e| e.to_string())?;
        Ok((result, result_of_guest))
    }

    /// Try something with copies of these computers. Afterwards, everything is as before.
    pub fn on_copies<T>(&mut self, who: [usize; 2], trial: impl FnOnce(&mut Self) -> T) -> T {
        let files = self.storage.memory.files.lock().unwrap().clone();
        let keys = self.truth.keys.len();
        let originals = who.map(|computer| {
            let copy = self.computers[computer].copied();
            std::mem::replace(&mut self.computers[computer], copy)
        });
        let result = trial(self);
        for (computer, original) in who.into_iter().zip(originals) {
            self.computers[computer] = original;
        }
        *self.storage.memory.files.lock().unwrap() = files;
        for by_guest in [false, true] {
            self.storage.take_written(by_guest);
        }
        self.truth.keys.truncate(keys);
        result
    }

    /// Look into new packs without checking them. Those that nobody can open stay unknown.
    pub fn learn_written(&mut self) {
        for computer in &self.computers {
            for key in computer.opened.ring.keys() {
                self.truth.learn_key(key);
            }
        }
        for by_guest in [false, true] {
            for Written { name, data, .. } in self.storage.take_written(by_guest) {
                let store = &self.computers[0].opened.store;
                if let Ok((key, pack)) = self.truth.open(store, &data) {
                    self.library.add(&name, key, &pack);
                }
            }
        }
    }

    // What has to be true after every step

    /// Compare what a computer thinks with the reference, and look at every file that it has
    /// written since the last time.
    fn check(&mut self, computer: usize) -> Check {
        self.check_as(computer, false)
    }

    fn check_as(&mut self, computer: usize, is_guest: bool) -> Check {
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
        for file in self.storage.take_written(is_guest) {
            self.check_file(computer, &file)
                .map_err(|e| format!("computer {computer} has written {}: {e}", file.name))?;
        }
        self.check_clean_keys()
    }

    fn check_file(&mut self, writer: usize, Written { name, data, .. }: &Written) -> Check {
        let store = self.store(writer);
        let brain = self.truth.brain_of(store);
        if let Some((_, holder)) = name.strip_prefix("keys/").and_then(parse_wrapped_name) {
            // "And to nobody else."
            let belongs = brain.belongs(self.truth.holders[&holder]);
            return same("a key only for those who belong", belongs, true);
        }
        if !name.starts_with("packs/") {
            return Ok(());
        }
        let (key, pack) = self.truth.open(store, data)?;
        if !brain.belongs(self.signer(writer)) || !brain.is_clean(key) {
            // Only news about members, with what their authors had seen. No contents.
            same("contents that others can read", pack.blobs.len(), 0)?;
            let ids: Vec<OpId> = pack.ops.iter().map(|signed| signed.id()).collect();
            let history = &self.truth.history;
            let news = history.all().iter();
            let news = news.filter(|change| history.change(*change).act != Act::Save);
            let news = history.with_past(news.collect());
            let others = self.truth.set(&ids).without(news);
            same("changes that are no news", others, Set::EMPTY)?;
        } else {
            let heard = self.truth.changes_on(store);
            for other in 0..self.computers.len() {
                // Whoever has a kit that belongs can read everything anyway. On their computer, the
                // app keeps the keys at once, also if this writer has not heard of it yet.
                let mut let_in = self.let_in.iter();
                let has_kit = let_in.any(|(who, by)| *who == other && !by.is_part_of(heard));
                if is_out(&brain, self.signer(other)) && !has_kit {
                    let opened = Pack::open(store.vault(), self.keys_of(other).iter(), data);
                    let what = format!("{other} is out and opens it");
                    same(what, opened.is_ok(), false)?;
                }
            }
        }
        self.library.add(name, key, &pack);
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

    // Who can have what

    /// All that are left: the computers that still work, and the recovery kits on paper.
    pub fn readers(&self) -> Vec<Reader> {
        let computers = (0..self.computers.len()).filter(|c| !self.broken.contains(c));
        let kits = (0..self.kits.len()).map(Reader::Kit);
        computers.map(Reader::Computer).chain(kits).collect()
    }

    fn signer_of(&self, reader: &Reader) -> Option<Signer> {
        match reader {
            Reader::Computer(computer) => Some(self.signer(*computer)),
            Reader::Kit(kit) => {
                let id = self.kits[*kit].public().kit_id();
                self.truth.signers.get(&id).copied()
            }
        }
    }

    /// The numbers of the vault keys that somebody has, or finds in the storage.
    pub fn keys_for(&self, reader: &Reader) -> BTreeSet<usize> {
        let mut keys: Vec<KeyId> = Vec::new();
        let me = match reader {
            Reader::Computer(computer) => {
                let opened = &self.computers[*computer].opened;
                keys.extend(opened.ring.keys().map(|key| key.id().clone()));
                opened.store.me().clone()
            }
            Reader::Kit(kit) => self.kits[*kit].public().id(),
        };
        let names = self.storage.memory.names("keys/").into_iter();
        let wrapped = names.filter_map(|name| parse_wrapped_name(name.strip_prefix("keys/")?));
        keys.extend(
            wrapped
                .filter(|(_, holder)| *holder == me)
                .map(|(key, _)| key),
        );
        let numbers = keys.iter().filter_map(|key| self.truth.number(key));
        numbers.collect()
    }

    /// What somebody has already, or would get with the next exchange if they have these keys.
    pub fn within_reach(&self, reader: &Reader, keys: &BTreeSet<usize>) -> BTreeSet<Item> {
        let packs = self.storage.memory.names("packs/");
        let mut items = self.library.read(&packs, keys);
        if let Reader::Computer(computer) = reader {
            items.extend(on_disk(self.store(*computer)));
        }
        items
    }

    /// Those that belong once everybody has heard of everything.
    pub fn members(&self) -> Vec<Reader> {
        let brain = self.truth.brain();
        let mut readers = self.readers();
        readers.retain(|reader| self.signer_of(reader).is_some_and(|s| brain.belongs(s)));
        readers
    }

    pub fn describe(&self, item: &Item) -> String {
        let mut places = self.truth.places.iter();
        match places.find(|(id, _)| id.as_str() == item) {
            Some((_, place)) => self.truth.history.name(*place),
            None => format!("the content {item}"),
        }
    }

    /// Remember what everybody can have now. Returns who belongs and could have had something
    /// before, but can't any more.
    pub fn look_around(&mut self) -> Vec<(Reader, BTreeSet<Item>)> {
        let members = self.members();
        let mut all = Vec::new();
        for reader in self.readers() {
            let now = self.within_reach(&reader, &self.keys_for(&reader));
            let lost = self.library.look(reader.clone(), now);
            if !lost.is_empty() && members.contains(&reader) {
                all.push((reader, lost));
            }
        }
        if !all.is_empty() {
            self.count("a member can't have something for a while");
        }
        all
    }

    // What the person does

    pub fn save(&mut self, computer: usize) {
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
            self.exchange(computer).map_err(|e| e.to_string())?;
        }
        self.check(computer)?;
        self.look_around();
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
        let store = self.store(computer);
        let others = store.state().membership.active().map(|(id, _)| id.clone());
        let others = self.in_order(others.filter(|id| id != store.me()).collect());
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

    /// Say that a computer is in wrong hands since some time, and that others were shut out by
    /// mistake. This works as in the app, with the computer itself or with a kit.
    pub fn decide(&mut self, computer: usize, dice: &mut Dice) -> Check {
        let store = self.store(computer);
        let (me, membership) = (store.me().clone(), &store.state().membership);
        let kits: Vec<&SecretKey> = self.kits.iter().filter(|k| kit_fits(store, k)).collect();
        let is_in = membership.belongs(&me);
        let with_kit = !kits.is_empty() && (!is_in || dice.chance(50));
        let kit = with_kit.then(|| kits[dice.below(kits.len())].clone());
        let others = membership.members.keys().filter(|id| **id != me);
        let others = self.in_order(others.cloned().collect());
        if others.is_empty() || !is_in && kit.is_none() {
            return Ok(());
        }
        let device = others[dice.below(others.len())].clone();
        let out = others.iter().filter(|id| membership.is_out(id));
        let mut back: BTreeSet<DeviceId> = out.filter(|_| dice.chance(50)).cloned().collect();
        back.remove(&device);
        let entries = store.entries().filter(|entry| entry.op.dev == device);
        let times: Vec<i64> = entries.map(|entry| entry.op.at).collect();
        let is_since = !times.is_empty() && dice.chance(60);
        let until = is_since.then(|| times[dice.below(times.len())] - 1);
        let is_done = self.shut_out(computer, kit.as_ref(), device, until, &back)?;
        self.count(match is_done {
            true => "decision",
            false => "decision that the app refuses",
        });
        Ok(())
    }

    /// Shut out a computer. Nothing counts any more that it did after some moment, if there is one.
    /// Returns whether the app allows it.
    pub fn shut_out(
        &mut self,
        computer: usize,
        kit: Option<&SecretKey>,
        device: DeviceId,
        until: Option<i64>,
        back: &BTreeSet<DeviceId>,
    ) -> Result<bool, String> {
        let store = &mut self.computers[computer].opened.store;
        let me = store.me().clone();
        let signer = kit.map_or(me.clone(), |kit| kit.public().kit_id());
        let mut keep: Vec<&DeviceId> = back.iter().collect();
        keep.extend([&me, &signer]);
        let last = store.last_to_count(&device, until, &keep);
        let actions = store.removals(&signer, Action::DeviceRemove { device, last }, back);
        let after = store.preview_all(&signer, &actions);
        let was_in = store.state().membership.belongs(&me);
        if was_in && !after.belongs(&me) || !after.belongs(&signer) {
            return Ok(false);
        }
        let signed = store.write(|w| {
            let mut actions = actions.into_iter();
            actions.try_for_each(|action| match kit {
                Some(kit) => w.add_as(kit, action).map(drop),
                None => w.add(action).map(drop),
            })
        });
        signed.map_err(|e| e.to_string())?;
        if let Some(kit) = kit {
            self.keep_keys_of(kit, computer)?;
        }
        self.check(computer)?;
        Ok(true)
    }

    /// The person has typed their kit on this computer, and has just removed somebody with it. "If
    /// it is in again after that, it also keeps all vault keys that the kit opens."
    fn keep_keys_of(&mut self, kit: &SecretKey, computer: usize) -> Check {
        let before = self.keys_of(computer).len();
        let Opened { store, ring } = &mut self.computers[computer].opened;
        let result = keep_keys_of(kit, store, ring, &self.storage.memory);
        same("may keep the keys", result.is_ok(), self.is_in(computer))?;
        if result.is_err() {
            return same("keys", self.keys_of(computer).len(), before);
        }
        self.truth.learn(&self.computers[computer]);
        let kit = self.truth.signers[&kit.public().kit_id()];
        let known = self.truth.changes_on(self.store(computer));
        self.let_in
            .push((computer, self.truth.history.log(kit).and(known)));
        Ok(())
    }

    /// Add a computer with a code.
    pub fn invite(&mut self, computer: usize) -> Check {
        self.sync(computer)?;
        if !self.is_in(computer) {
            return Ok(());
        }
        let name = self.name("I");
        let before = self.storage.memory.names("");
        let new = self.computers[computer].invite(&self.storage.memory, &name);
        let files = self.storage.memory.files.lock().unwrap().clone();
        for (name, data) in files.iter().filter(|(name, _)| !before.contains(name)) {
            self.storage.remember(name, data);
        }
        self.check(computer)?;
        self.computers.push(new);
        self.count("invitation");
        self.sync(self.computers.len() - 1).map(|_| ())
    }

    /// Restore the brain on a new computer. The person says that some of the others are lost, and that
    /// some were shut out by mistake.
    fn restore(&mut self, dice: &mut Dice) -> Check {
        let name = self.name("R");
        let kit = self.kits[dice.below(self.kits.len())].clone();
        let dir = tempfile::tempdir().unwrap();
        let keychain = in_file(dir.path());
        let mut recovery = match Recovery::open(dir.path(), &*keychain, &self.storage, &kit) {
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
                self.keep_what_was_tried(&kit);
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
                self.count("answers that contradict each other");
                // "Nothing if a try with other answers has failed."
                let Some(preview) = preview else {
                    return Ok(());
                };
                let is_as_wanted = |(id, signer): (&DeviceId, &Signer)| {
                    self.truth.history.is_kit(*signer)
                        || preview.belongs(id) == wanted.contains(*signer)
                };
                let is_possible = self.truth.signers.iter().all(is_as_wanted);
                return same("the answers contradict each other", is_possible, false);
            }
            // Somebody would be in whom the person has not seen, for example the new computer from
            // the first try.
            Err(SetupError::Changed) => {
                self.count("restore after which the person has to look again");
                self.keep_what_was_tried(&kit);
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

    /// A new computer has written something and is not there any more. Its vault keys lie in the
    /// storage for the kit, if anybody can have them.
    fn keep_what_was_tried(&mut self, kit: &SecretKey) {
        let holder = kit.public().id();
        for (name, data) in self.storage.memory.files.lock().unwrap().iter() {
            let wrapped = name.strip_prefix("keys/").and_then(parse_wrapped_name);
            if wrapped.is_some_and(|(_, id)| id == holder)
                && let Ok(key) = VaultKey::unwrap(kit, data)
            {
                self.truth.learn_key(&key);
            }
        }
        self.learn_written();
    }

    /// What the person says in a recovery about those that are shown there.
    fn answers(&self, shown: &Recovery, members: Set, name: &str, dice: &mut Dice) -> Answers {
        let mut answers = Answers {
            computer: name.to_owned(),
            ..Answers::default()
        };
        let asked = shown.computers().iter().chain(shown.removed());
        for id in self.in_order(asked.cloned().collect()) {
            if members.contains(self.truth.signers[&id]) {
                if dice.chance(25) {
                    answers.gone.insert(id);
                }
            } else if dice.chance(30) {
                answers.back.insert(id);
            }
        }
        answers
    }

    pub fn step(&mut self, dice: &mut Dice) -> Check {
        let computer = dice.below(self.computers.len());
        if self.broken.contains(&computer) {
            return Ok(());
        }
        let is_offline = self.offline.contains(&computer);
        let has_room = self.computers.len() < 8;
        match dice.below(100) {
            0..20 if self.is_in(computer) => {
                self.save(computer);
                self.check(computer)
            }
            20..27 => {
                if !self.offline.remove(&computer) {
                    self.offline.insert(computer);
                }
                Ok(())
            }
            27..30 if has_room => {
                let copy = self.computers[computer].copied();
                // The keys that this one got from a kit are on the copy, too.
                let let_in = self.let_in.iter().filter(|(who, _)| *who == computer);
                let number = self.computers.len();
                let let_in: Vec<(usize, Set)> = let_in.map(|(_, by)| (number, *by)).collect();
                self.let_in.extend(let_in);
                self.computers.push(copy);
                self.count("copy");
                Ok(())
            }
            30..33 if self.computers.len() > self.broken.len() + 2 => {
                self.broken.insert(computer);
                self.count("computer that nobody can use again");
                Ok(())
            }
            33..37 if is_offline => self.change_members(computer, dice),
            _ if is_offline => Ok(()),
            // "The program signs changes about members only right after it has fetched everything,
            // and sends them at once."
            33..42 => {
                self.sync(computer)?;
                self.change_members(computer, dice)?;
                self.sync(computer).map(|_| ())
            }
            42..48 => {
                self.sync(computer)?;
                self.decide(computer, dice)?;
                self.sync(computer).map(|_| ())
            }
            48..65 => self.sync(computer).map(|_| ()),
            65..75 => self.sync_with_problems(computer, dice),
            75..83 => {
                let guest = dice.below(self.computers.len());
                let is_there = !self.broken.contains(&guest) && !self.offline.contains(&guest);
                match guest != computer && is_there {
                    true => self.sync_at_once(computer, guest, dice.below(30)),
                    false => Ok(()),
                }
            }
            83..92 if has_room => self.invite(computer),
            92..97 if has_room => self.restore(dice),
            97..100 => self.work_hard(computer),
            _ => Ok(()),
        }
    }
}
