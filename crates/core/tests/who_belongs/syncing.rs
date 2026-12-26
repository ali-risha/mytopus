//! What has to be true once everybody has exchanged with the storage again, no matter what happened
//! before: computers that were offline or are gone, storage problems, removals, and kits.

use std::collections::{BTreeMap, BTreeSet};

use mytopus_core::ids::Digest;
use mytopus_core::items::Who;
use mytopus_core::keychain::in_file;
use mytopus_core::op::Action;
use mytopus_core::ring::parse_wrapped_name;
use mytopus_core::setup::{Recovery, SetupError};
use mytopus_core::store::Store;
use mytopus_core::sync::{Report, SyncError};

use super::compare::{Check, same};
use super::histories::Dice;
use super::library::{Item, Reader, on_disk};
use super::office::Office;
use super::reference::Brain;
use super::seeds;
use super::set::Set;

/// Everything that some of them together can have.
struct Reach {
    items: BTreeSet<Item>,
    /// The changes among it that can be taken in, because all that they have seen is there, too.
    changes: Set,
    /// The keys that they have.
    keys: BTreeSet<usize>,
}

impl Reach {
    fn of(office: &Office, readers: &[Reader]) -> Self {
        let items: BTreeSet<Item> = readers
            .iter()
            .flat_map(|reader| office.within_reach(reader, &office.keys_for(reader)))
            .collect();
        let places = office.truth.places.iter();
        let there: Set = places
            .filter(|(id, _)| items.contains(id.as_str()))
            .map(|(_, place)| *place)
            .collect();
        Self {
            changes: office.truth.history.taken_in(there),
            keys: readers.iter().flat_map(|r| office.keys_for(r)).collect(),
            items,
        }
    }
}

/// The text of each change that saves one.
fn contents(store: &Store) -> BTreeMap<&str, &Digest> {
    let entries = store.entries();
    let puts = entries.filter_map(|entry| match &entry.op.action {
        Action::Put { body, .. } => Some((entry.id.as_str(), body)),
        _ => None,
    });
    puts.collect()
}

impl Office {
    /// Everybody is online and exchanges twice. Then all promises have to be true.
    fn settle(&mut self) -> Check {
        let online: Vec<usize> = (0..self.computers.len())
            .filter(|computer| !self.broken.contains(computer))
            .collect();
        for _ in 0..2 {
            for computer in &online {
                self.sync(*computer)?;
            }
        }
        // What nobody has sent before a computer broke is gone. That is nobody's fault.
        let known = online.iter().fold(Set::EMPTY, |all, computer| {
            all.or(self.truth.changes_on(self.store(*computer)))
        });
        let brain = Brain::of(&self.truth.history, known);
        for (text, change) in &self.saved {
            let author = self.truth.history.change(*change).by;
            let is_good = brain.belongs(author) && !self.truth.was_shut_out(author);
            if is_good && known.contains(*change) {
                let counts = brain.counting().contains(*change);
                same(format!("{text} counts"), counts, true)?;
            }
        }
        let (members, others): (Vec<usize>, Vec<usize>) = online
            .into_iter()
            .partition(|computer| brain.belongs(self.signer(*computer)));
        let readers: Vec<Reader> = members.iter().copied().map(Reader::Computer).collect();
        let together = Reach::of(self, &readers);
        for computer in &members {
            self.has_everything(*computer, &together)?;
        }
        if let Some(member) = members.first() {
            self.check_wrapped_keys(&together)?;
            self.check_kits(&together)?;
            self.check_others(*member, &others)?;
        }
        self.check_that_nothing_is_lost()
    }

    /// "A device that belongs gives all such keys that it has to everybody who belongs." So each of
    /// them has everything that any of them can have.
    fn has_everything(&mut self, computer: usize, together: &Reach) -> Check {
        let report = self.sync(computer)?;
        let store = self.store(computer);
        let changes = self.truth.changes_on(store);
        same(format!("changes on {computer}"), changes, together.changes)?;
        let has_text = |body: &Digest| together.items.contains(body.as_str());
        let counted: BTreeSet<&str> = store.counted().map(|entry| entry.id.as_str()).collect();
        let texts = contents(store).into_iter();
        let texts = texts.filter(|(change, _)| counted.contains(change));
        let (there, missing): (Vec<_>, Vec<_>) = texts.partition(|(_, body)| has_text(body));
        let disk = on_disk(store);
        let is_here = there.iter().all(|(_, body)| disk.contains(body.as_str()));
        same(format!("{computer} has all texts"), is_here, true)?;
        same("missing contents", report.missing_contents, missing.len())?;
        same("no key", report.no_key, false)?;
        let has_missing = !missing.is_empty();

        let unreadable = self.unreadable(&Reader::Computer(computer), together)?;
        same("too many bad files", report.unreadable > unreadable, false)?;
        self.says_what_it_lacks(computer, &report)?;
        // Something waits for a change that nobody can have.
        let waits = self.truth.places.iter().any(|(id, place)| {
            together.items.contains(id.as_str()) && !together.changes.contains(*place)
        });
        same("missing changes", report.missing.is_empty() || waits, true)?;
        if !report.missing.is_empty() || has_missing {
            self.count("member for whom something is missing for good");
        }
        if report.unreadable > 0 {
            self.count("member with a file that it can never open");
        }
        Ok(())
    }

    /// "In all these cases there are files that a device can't open, and wrapped keys for others that
    /// it does not have. Then it says that it can't read the newest changes." Returns whether it does.
    fn says_what_it_lacks(&self, computer: usize, report: &Report) -> Result<bool, String> {
        let brain = self.truth.brain_of(self.store(computer));
        let mine = self.keys_for(&Reader::Computer(computer));
        let names = self.storage.memory.names("keys/");
        let is_reason = names.iter().any(|name| {
            let wrapped = name.strip_prefix("keys/").and_then(parse_wrapped_name);
            let (key, holder) = wrapped.expect("the name of a wrapped key");
            let is_mine = self
                .truth
                .number(&key)
                .is_some_and(|key| mine.contains(&key));
            // "Keys for somebody who is out as far as it knows are no reason."
            let is_gone = self.truth.holders.get(&holder).is_some_and(|holder| {
                let stays = brain.belongs(*holder) || brain.is_contested(*holder);
                brain.knows(*holder) && !stays
            });
            !is_mine && !is_gone
        });
        let expected = if is_reason { report.unreadable } else { 0 };
        same(
            format!("locked files of {computer}"),
            report.locked,
            expected,
        )?;
        Ok(expected > 0)
    }

    /// How many packs somebody can't open. "It may only be there if it holds a content that is in no
    /// other readable pack, or if nobody who belongs and can open it was online."
    fn unreadable(&self, reader: &Reader, together: &Reach) -> Result<usize, String> {
        let keys = self.keys_for(reader);
        let packs = self.storage.memory.names("packs/");
        let readable = self.library.read(&packs, &keys);
        let mut unreadable = 0;
        for name in &packs {
            // Only a computer that nobody has seen again can have a key that is unknown here.
            let content = self.library.content(name);
            if content.is_some_and(|content| keys.contains(&content.key)) {
                continue;
            }
            unreadable += 1;
            let Some(content) = content else { continue };
            let is_needed = !content.items.is_subset(&readable);
            let nobody_can = !together.keys.contains(&content.key);
            let what = format!("{reader:?} can't open {name}, and it is needed");
            same(what, is_needed || nobody_can, true)?;
        }
        Ok(unreadable)
    }

    /// "The wrapped keys of somebody who is out are deleted from the storage, but not if it is
    /// contested."
    fn check_wrapped_keys(&self, together: &Reach) -> Check {
        let brain = Brain::of(&self.truth.history, together.changes);
        for name in self.storage.memory.names("keys/") {
            let wrapped = name.strip_prefix("keys/").and_then(parse_wrapped_name);
            let (_, holder) = wrapped.ok_or("a name of no wrapped key")?;
            let Some(signer) = self.truth.holders.get(&holder) else {
                // The computer that came out of it was never seen again.
                let has_failed = self.counts.contains_key("restore that fails at first");
                same("a key for nobody", has_failed, true)?;
                continue;
            };
            let is_known = brain.knows(*signer);
            let stays = brain.belongs(*signer) || brain.is_contested(*signer);
            same(format!("{name} is still needed"), stays || !is_known, true)?;
        }
        Ok(())
    }

    /// Whoever has lost all computers gets everything back with a valid kit, and with no other.
    fn check_kits(&mut self, together: &Reach) -> Check {
        for (number, kit) in self.kits.clone().iter().enumerate() {
            let reader = Reader::Kit(number);
            let alone = Reach::of(self, std::slice::from_ref(&reader));
            let brain = Brain::of(&self.truth.history, alone.changes);
            let counting = brain.counting();
            let signer = self.truth.signers.get(&kit.public().kit_id());
            let belongs = |brain: &Brain| signer.is_some_and(|signer| brain.belongs(*signer));
            // A kit that was replaced finds no key any more.
            let is_valid = belongs(&brain) && !alone.keys.is_empty();
            let all = Brain::of(&self.truth.history, together.changes);
            let for_members = belongs(&all);
            let dir = tempfile::tempdir().unwrap();
            let recovery = Recovery::open(dir.path(), &*in_file(dir.path()), &self.storage, kit);
            // A computer that had not heard of its removal has made another kit, and has deleted the
            // keys of this one. So this one is contested and may not be able to read that. Or it is
            // the other one, which nobody else has heard of. Both must not look as if everything
            // was there.
            if is_valid && !for_members {
                let is_told = match recovery {
                    Ok(recovery) => recovery.is_incomplete(),
                    Err(e) => matches!(e, SetupError::Sync(SyncError::Incomplete)),
                };
                same(format!("kit {number} is incomplete"), is_told, true)?;
                let signer = signer.ok_or("a valid kit that nobody has made")?;
                let is_contested = all.is_contested(*signer);
                let has_reason = is_contested || !all.knows(*signer);
                same(format!("kit {number} can't know it"), has_reason, true)?;
                self.count(match is_contested {
                    true => "contested kit that can't read that it is",
                    false => "kit of somebody who is out, and nobody knows it",
                });
                continue;
            }
            same(format!("kit {number} is valid"), is_valid, for_members)?;
            let what = format!(
                "kit {number} opens the brain ({:?})",
                recovery.as_ref().err()
            );
            same(what, recovery.is_ok(), is_valid)?;
            let Ok(recovery) = recovery else {
                continue;
            };
            self.count("valid kit that opens everything");
            let store = recovery.store().ok_or("no store")?;
            let changes = self.truth.changes_on(store);
            same("changes for the kit", changes, alone.changes)?;
            let is_more = together.changes.is_part_of(changes);
            same("the kit knows less than the members", is_more, true)?;
            let texts = self.saved.iter();
            let texts = texts.filter(|(_, change)| counting.contains(*change));
            let texts: BTreeSet<String> = texts.map(|(text, _)| text.clone()).collect();
            let views = store.views(&Who::Person);
            let found: BTreeSet<String> = views.iter().map(|view| view.body.text.clone()).collect();
            let missing: Vec<&String> = texts.difference(&found).collect();
            let bodies = contents(store);
            let is_lost = |text: &&&String| {
                let (_, change) = self
                    .saved
                    .iter()
                    .find(|(saved, _)| saved == **text)
                    .unwrap();
                let id = self.truth.places.iter().find(|(_, place)| *place == change);
                let body = id.and_then(|(id, _)| bodies.get(id.as_str()));
                body.is_some_and(|body| !alone.items.contains(body.as_str()))
            };
            let lost = missing.iter().filter(is_lost).count();
            same("texts that the kit does not find", missing.len(), lost)?;
            let unreadable = self.unreadable(&reader, together)?;
            let has_reason = unreadable > 0 || lost > 0;
            same("is incomplete", recovery.is_incomplete(), has_reason)?;
            if has_reason {
                self.count("valid kit that can't open something");
            }
        }
        Ok(())
    }

    /// Whoever is out has heard of it, or can't read what the others write now, and says so.
    fn check_others(&mut self, member: usize, others: &[usize]) -> Check {
        let opened = &self.computers[member].opened;
        let current = opened.ring.current(&opened.store.state().membership);
        let current = current.ok_or("no key for new files")?.id().clone();
        for computer in others {
            let report = self.sync(*computer)?;
            if report.removed {
                self.count("somebody out who has heard of it");
                continue;
            }
            let ring = &self.computers[*computer].opened.ring;
            let is_locked = ring.get(&current).is_none();
            same(
                format!("{computer} has heard or can't read"),
                is_locked,
                true,
            )?;
            self.count(match self.says_what_it_lacks(*computer, &report)? {
                true => "somebody out who can't read that, and says so",
                false => "somebody out who can't notice it",
            });
        }
        Ok(())
    }

    /// "Nothing may get lost by it, no matter what this computer has not heard of yet, what other
    /// computers do at the same moment, and where the run stops."
    fn check_that_nothing_is_lost(&mut self) -> Check {
        let lost = self.look_around();
        let members = self.members();
        let can_have = members
            .iter()
            .map(|one| self.within_reach(one, &self.keys_for(one)));
        let together: BTreeSet<Item> = can_have.flatten().collect();
        for (reader, items) in lost {
            let gone: Vec<&Item> = items.difference(&together).collect();
            if let Some(item) = gone.iter().find(|item| !self.is_void(item)) {
                let what = self.describe(item);
                return Err(format!("{reader:?} could have {what}, and now nobody can"));
            }
            self.count(match gone.is_empty() {
                // There is a story about that in `undoing.rs`.
                true => "somebody can only get something back with the kit",
                false => "something void that nobody can have",
            });
        }
        Ok(())
    }

    /// Whether this was only done by somebody who is out for good, and does not count. As long as
    /// they have not heard of it, they shut out others, and delete the keys that they had given them.
    fn is_void(&self, item: &Item) -> bool {
        let (history, brain) = (&self.truth.history, self.truth.brain());
        let counting = brain.counting();
        let stores = (0..self.computers.len()).map(|computer| self.store(computer));
        let users = stores.flat_map(|store| {
            let contents = contents(store).into_iter();
            let users = contents.filter(|(_, body)| body.as_str() == item);
            users.map(|(change, _)| change).collect::<Vec<_>>()
        });
        let ids: BTreeSet<&str> = users.chain([item.as_str()]).collect();
        let places = self.truth.places.iter();
        let places = places.filter(|(id, _)| ids.contains(id.as_str()));
        let places: Vec<usize> = places.map(|(_, place)| *place).collect();
        let is_void = |place: &usize| {
            let by = history.change(*place).by;
            !counting.contains(*place) && !brain.belongs(by) && !brain.is_contested(by)
        };
        !places.is_empty() && places.iter().all(is_void)
    }
}

#[test]
fn real_computers_keep_what_the_rules_promise() {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut problems = Vec::new();
    for seed in seeds().step_by(100) {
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
            println!("seed {seed}: {problem}");
            problems.push((seed, problem));
        }
        for (what, count) in office.counts {
            *counts.entry(what).or_default() += count;
        }
    }
    println!("{counts:?}");
    println!("{} problems", problems.len());
    assert!(problems.is_empty(), "{:?}", problems.first());
}
