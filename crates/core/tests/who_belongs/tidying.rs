//! An attack on the way computers tidy up the storage. "Nothing may get lost by it, no matter what
//! this computer has not heard of yet, what other computers do at the same moment, and where the run
//! stops."
//!
//! This takes a situation from a random course, and tries every moment at which something can happen.
//! It does that with copies, so the course goes on as if nothing had been.

use std::collections::{BTreeMap, BTreeSet};
use std::thread::sleep;
use std::time::Duration;

use mytopus_core::setup::remove_computer;

use super::common::Computer;
use super::compare::Check;
use super::histories::Dice;
use super::library::{Item, Reader};
use super::office::Office;
use super::seeds;

/// What somebody who belongs can have, and with which keys.
struct Reach {
    reader: Reader,
    keys: BTreeSet<usize>,
    items: BTreeSet<Item>,
}

impl Office {
    fn reach(&self) -> Vec<Reach> {
        let members = self.members().into_iter();
        let reach = members.map(|reader| {
            let keys = self.keys_for(&reader);
            let items = self.within_reach(&reader, &keys);
            Reach {
                reader,
                keys,
                items,
            }
        });
        reach.collect()
    }

    /// The second one does a whole exchange during that of the first one. Try every moment for that.
    fn let_another_one_come_in(&mut self, first: usize, second: usize) -> Check {
        let before = self.reach();
        let mut calls = 0;
        while self.on_copies([first, second], |office| {
            let (result, result_of_guest) = office.exchange_at_once(first, second, calls)?;
            let Some(result_of_guest) = result_of_guest else {
                return Ok(false);
            };
            result.and(result_of_guest).map_err(|e| e.to_string())?;
            office.count("moment at which another one comes in");
            office.compare(&before, first, second)?;
            Ok::<_, String>(true)
        })? {
            calls += 1;
        }
        Ok(())
    }

    /// The exchange of the first one stops. Try every moment for that, too.
    fn let_it_stop(&mut self, first: usize, second: usize) -> Check {
        let before = self.reach();
        let mut calls = 1;
        while self.on_copies([first, second], |office| {
            office.storage.memory.fail_after(calls);
            let result = office.exchange(first);
            office.storage.memory.fail_after(0);
            if result.is_ok() {
                return Ok(false);
            }
            office.count("moment at which it stops");
            office.compare(&before, first, second)?;
            Ok::<_, String>(true)
        })? {
            calls += 1;
        }
        Ok(())
    }
    /// Whether everybody can still have all that they could have before.
    fn compare(&mut self, before: &[Reach], first: usize, second: usize) -> Check {
        let both = [first, second].map(Reader::Computer);
        if let Some(lost) = self.lost(before, &both) {
            self.example("gone if both computers break now", lost);
        }
        for _ in 0..2 {
            self.exchange(second).map_err(|e| e.to_string())?;
        }
        if let Some(lost) = self.lost(before, &both[..1]) {
            self.example("gone if the first computer breaks now", lost);
        }
        for computer in [first, second, first, second] {
            self.exchange(computer).map_err(|e| e.to_string())?;
        }
        match self.lost(before, &[]) {
            Some(lost) => Err(format!("{lost}, also after they have exchanged again")),
            None => Ok(()),
        }
    }

    /// Something that somebody can't have any more. This is about packs, not about keys: whoever had
    /// a key before still has it here.
    fn lost(&mut self, before: &[Reach], broken: &[Reader]) -> Option<String> {
        self.learn_written();
        let mut others = before.iter().filter(|r| !broken.contains(&r.reader));
        others.find_map(
            |Reach {
                 reader,
                 keys,
                 items,
             }| {
                let mut all_keys = self.keys_for(reader);
                all_keys.extend(keys);
                let now = self.within_reach(reader, &all_keys);
                let item = items.difference(&now).next()?;
                Some(format!("{reader:?} can't have {}", self.describe(item)))
            },
        )
    }

    /// Give the first one something to tidy up, or a reason to send everything again.
    fn prepare(&mut self, first: usize, second: usize, dice: &mut Dice) -> Check {
        self.count("attack");
        match dice.below(6) {
            0 | 1 => self.decide(first, dice),
            2 => self.decide(second, dice),
            3 if self.truth.history.len() < 50 && self.is_in(first) => {
                // One of the next exchanges merges all of these.
                for _ in 0..36 + dice.below(6) {
                    self.save(first);
                    self.exchange(first).map_err(|e| e.to_string())?;
                }
                self.sync(first)?;
                self.save(first);
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// X has made a vault key, and A and H have sent texts with it. Then the person says on both of them
/// that X was in wrong hands before that. So the key does not count any more, and both want to send
/// everything again and to delete the old packs.
fn both_tidy_up(attack: impl Fn(&mut Office, usize, usize) -> Check) -> Check {
    let mut office = Office::new();
    let [a, h, x, v] = [0, 1, 2, 3];
    for _ in [h, x, v] {
        office.invite(a)?;
    }
    let before = office.store(x).now();
    sleep(Duration::from_millis(5));
    office.sync(x)?;
    let gone = office.store(v).me().clone();
    let store = &mut office.computers[x].opened.store;
    remove_computer(store, &gone).map_err(|e| e.to_string())?;
    office.sync(x)?;
    for computer in [a, h, a] {
        office.sync(computer)?;
        office.save(computer);
        office.sync(computer)?;
    }
    let thief = office.store(x).me().clone();
    for computer in [a, h] {
        office.sync(computer)?;
    }
    let mut packs = office.storage.memory.names("packs/");
    // The first key is from the genesis record.
    packs.retain(|name| {
        office
            .library
            .content(name)
            .is_some_and(|pack| pack.key > 0)
    });
    assert!(packs.len() > 2);
    let nobody = BTreeSet::new();
    for computer in [a, h] {
        assert!(office.shut_out(computer, None, thief.clone(), Some(before), &nobody)?);
    }
    attack(&mut office, a, h)?;
    // Nothing is away for a while either, not even if one of them breaks at that moment.
    assert_eq!(office.examples, BTreeMap::new());

    let texts = office.computers[a].texts();
    for computer in [a, h, a] {
        office.sync(computer)?;
    }
    let left = office.storage.memory.names("packs/");
    assert!(packs.iter().all(|name| !left.contains(name)));
    let restored = Computer::restored(&office.storage.memory, &office.kits[0], "R");
    assert_eq!(restored.map_err(|e| e.to_string())?.texts(), texts);
    Ok(())
}

#[test]
fn two_computers_can_delete_the_same_packs_at_the_same_moment() -> Check {
    both_tidy_up(Office::let_another_one_come_in)
}

#[test]
fn a_computer_can_stop_while_it_deletes_packs() -> Check {
    both_tidy_up(Office::let_it_stop)
}
/// The same with whatever comes out of a random course.
#[test]
#[ignore = "takes minutes"]
fn nothing_gets_lost_at_any_moment() {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut examples = BTreeMap::new();
    let mut problems = Vec::new();
    for seed in seeds().step_by(100) {
        let mut dice = Dice::new(seed as u64);
        let mut office = Office::new();
        let result = (|| {
            for _ in 0..10 + dice.below(20) {
                office.step(&mut dice)?;
                if office.truth.history.len() > 80 {
                    break;
                }
            }
            let all = 0..office.computers.len();
            let there: Vec<usize> = all.filter(|c| !office.broken.contains(c)).collect();
            // Whoever is out only reads, so there would be less to try.
            let inside = there.iter().filter(|computer| office.is_in(**computer));
            let inside: Vec<usize> = inside.copied().collect();
            let second = there[dice.below(there.len())];
            let Some(first) = inside.into_iter().find(|computer| *computer != second) else {
                return Ok(());
            };
            office.prepare(first, second, &mut dice)?;
            office.let_another_one_come_in(first, second)?;
            office.let_it_stop(first, second)
        })();
        if let Err(problem) = result {
            println!("seed {seed}: {problem}");
            problems.push((seed, problem));
        }
        for (what, count) in office.counts {
            *counts.entry(what).or_default() += count;
        }
        for (what, example) in office.examples {
            let example = format!("seed {seed}: {example}");
            examples.entry(what).or_insert(example);
        }
    }
    println!("{counts:?}\n{examples:?}");
    println!("{} problems", problems.len());
    assert!(problems.is_empty(), "{:?}", problems.first());
}
