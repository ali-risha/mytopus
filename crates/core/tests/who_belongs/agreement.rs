//! The real code has to say the same as the reference about every history.

use std::collections::BTreeMap;

use mytopus_core::op::{Action, Signed};
use mytopus_core::store::{Incoming, Store};
use tempfile::TempDir;

use super::compare::{Check, last_to_count, read_as, same, same_members, same_result, same_store};
use super::histories::{Dice, EVERYTHING, World};
use super::real::{Real, start};
use super::reference::{Act, Brain, History, Signer};
use super::search::{A_THEFT, Setting, all_histories};
use super::set::Set;
use super::{seeds, steps};

/// Later than everything in a history.
const NOW: i64 = 1_000_000_000;

#[test]
fn it_works_out_the_same() {
    for seed in seeds() {
        let mut dice = Dice::new(seed as u64);
        let mut world = World::random(&mut dice, &EVERYTHING);
        let has_shared_keys = dice.chance(50);
        for round in 0..2 {
            let real = Real::new(&world.history, has_shared_keys);
            let mut views = vec![world.history.all()];
            views.extend(world.computers.iter().take(2).map(|computer| computer.view));
            views.extend((0..2).map(|_| dice.some_of(world.history.all())));
            for view in views {
                if let Err(problem) = same_result(&real, view) {
                    panic!("seed {seed}, round {round}: {problem}\nview {view:?}\n{world}");
                }
            }
            world.everything_arrives(dice.chance(50));
            for _ in 0..5 {
                world.evil_change(&mut dice);
            }
        }
    }
}

/// Long rows of additions, and more vault keys than those that can be clean.
#[test]
fn it_works_out_the_same_for_long_quarrels() {
    let (mut longest, mut most_keys, mut old_keys) = (0, 0, 0);
    for seed in seeds() {
        let mut dice = Dice::new(seed as u64);
        let world = World::quarrel(&mut dice);
        let real = Real::new(&world.history, dice.chance(50));
        let mut views = vec![world.history.all()];
        views.extend((0..4).map(|_| world.history.with_past(dice.some_of(world.history.all()))));
        for view in views {
            if let Err(problem) = same_result(&real, view) {
                panic!("seed {seed}: {problem}\nview {view:?}\n{world}");
            }
        }
        let brain = Brain::of(&real.history, real.history.all());
        let grounds = brain.counting().iter();
        let grounds = grounds.map(|c| real.history.ground_of(c, brain.here()).len());
        longest = longest.max(grounds.max().unwrap_or(0));
        let keys = brain.announcements_by_age().len();
        most_keys = most_keys.max(keys);
        old_keys += usize::from(keys > 5);
    }
    println!(
        "up to {longest} additions behind a change, up to {most_keys} keys, {old_keys} times more than 5"
    );
    assert!(old_keys > 0, "nothing to check");
}

#[test]
fn it_agrees_on_all_short_histories() {
    let a_thief = Setting {
        steps: steps(2),
        a_new_key: true,
        ..A_THEFT
    };
    let a_kit_too = Setting {
        a_stolen_kit: true,
        ..a_thief
    };
    let mistakes = Setting {
        steps: steps(1),
        no_mistakes: false,
        a_copy: true,
        ..a_kit_too
    };
    for setting in [a_thief, a_kit_too, mistakes] {
        let count = all_histories(setting, &mut |world| {
            let real = Real::new(&world.history, false);
            if let Err(problem) = same_result(&real, world.history.all()) {
                panic!("{problem}\n{world}");
            }
        });
        println!("{setting:?}: {count} histories");
    }
}

/// A computer with files on the disk.
struct Machine {
    dir: TempDir,
    owner: Signer,
    store: Store,
    /// What has arrived from the storage, also if it is wrong or has to wait.
    arrived: Set,
    /// What has arrived with a wrong signature.
    forged: Set,
    left: Vec<Signed>,
    /// How often a computer was removed here, how often somebody had to be shut out once more for
    /// that, and how often more counts then of somebody who was out and stays out.
    removals: [usize; 3],
}

impl Machine {
    fn new(real: &Real, owner: Signer) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = real.holder(owner).secret.clone();
        let mut store = Store::create(dir.path(), key, &start().signed).unwrap();
        store.set_clock(|| NOW);
        Self {
            dir,
            owner,
            store,
            arrived: Set::EMPTY,
            forged: Set::EMPTY,
            left: Vec::new(),
            removals: [0; 3],
        }
    }

    /// Some files arrive in any order, and with them copies of some changes that somebody has
    /// signed with the wrong key.
    fn receive(&mut self, real: &Real, piece: Set, forged: Set, dice: &mut Dice) -> Check {
        let before = Brain::of(&real.history, self.arrived).here();
        self.arrived = self.arrived.or(piece);
        self.forged = self.forged.or(forged);
        let mut ops = std::mem::take(&mut self.left);
        ops.extend(piece.iter().map(|change| real.signed(change)));
        ops.extend(forged.iter().map(|change| real.forged(change)));
        let order = dice.shuffled(Set::below(ops.len().min(128)));
        for (place, other) in order.into_iter().enumerate() {
            ops.swap(place, other);
        }
        let incoming = Incoming {
            ops,
            ..Incoming::default()
        };
        let report = self.store.ingest(incoming).map_err(|e| e.to_string())?;
        same_store(real, self.arrived, &self.store)?;

        let here = Brain::of(&real.history, self.arrived).here();
        let new = here.without(before);
        same("how many are new", report.added, new.len())?;
        let is_mine = |change: &usize| real.history.change(*change).by == self.owner;
        let has_own = new.iter().any(|change| is_mine(&change));
        same("is copied", report.copied, has_own)?;
        let left = report.left.ops.iter().filter_map(|s| real.place(&s.id()));
        let left: Set = left.collect();
        let waiting = self.arrived.without(here);
        let right = waiting.iter().filter(|c| !real.history.is_refused(*c));
        let is_lost = right.collect::<Set>().without(left);
        same("changes that got lost", is_lost, Set::EMPTY)?;
        let too_much = left.without(waiting.or(self.forged));
        same("changes that nobody sent", too_much, Set::EMPTY)?;
        self.left = report.left.ops;
        Ok(())
    }

    fn open_again(&mut self, real: &Real) -> Check {
        let key = real.holder(self.owner).secret.clone();
        self.store = Store::open(self.dir.path(), key).map_err(|e| e.to_string())?;
        self.store.set_clock(|| NOW);
        same_store(real, self.arrived, &self.store)
            .map_err(|problem| format!("after opening it again: {problem}"))
    }

    fn known(&self, real: &Real) -> Set {
        let brain = Brain::of(&real.history, self.arrived);
        let signers = real.history.signers();
        signers.filter(|signer| brain.knows(*signer)).collect()
    }

    /// Somebody signs something here. "`Store::preview` shows that before anything is signed."
    fn sign(&mut self, real: &mut Real, dice: &mut Dice) -> Check {
        let by = match dice.chance(50) {
            true => self.owner,
            false => dice.one_of(self.known(real)).expect("the first ones"),
        };
        if !self.known(real).contains(by) {
            return Ok(());
        }
        let here = Brain::of(&real.history, self.arrived).here();
        let belongs = Brain::of(&real.history, here).belongs(by);
        let mut next = real.clone();
        let act = anything(&mut next.history, here, dice);
        let has_room = match act {
            Act::Add(device) => additions(&next.history, here, device) < MOST_ADDITIONS,
            _ => true,
        };
        let place = next.sign(by, here, act, NOW);
        let action = next.op(place).action.clone();
        let after = Brain::of(&next.history, here.with(place));
        let preview = self.store.preview(real.id(by), &action);
        let what = format!("{} signs {action:?}", real.history.signer_name(by));
        same_members(&next, &after, &preview).map_err(|e| format!("preview, {what}: {e}"))?;

        let is_kit = real.history.is_kit(by);
        if by != self.owner && !is_kit || is_kit && !action.is_for_kits() {
            return Ok(());
        }
        let secret = &real.holder(by).secret;
        let signed = self.store.write(|w| match is_kit {
            true => w.add_as(secret, action),
            false => w.add(action),
        });
        let is_allowed = belongs && has_room;
        same(format!("can sign, {what}"), signed.is_ok(), is_allowed)?;
        if let Ok(id) = signed {
            same("the change", id, next.op_id(place))?;
            let result = &self.store.state().membership;
            same("the preview is right", *result == preview, true)?;
            *real = next;
            self.arrived = self.arrived.with(place);
            same_store(real, self.arrived, &self.store).map_err(|e| format!("{what}: {e}"))?;
        }
        Ok(())
    }

    /// "A removal can undo others. Whoever would come in again by that without a word of the person is
    /// shut out once more in the same step. Then `last` only has what counted before."
    fn remove(&mut self, real: &mut Real, dice: &mut Dice) -> Check {
        let brain = Brain::of(&real.history, self.arrived);
        let (here, members, counting) = (brain.here(), brain.members(), brain.counting());
        let is_kit = |signer: &Signer| real.history.is_kit(*signer);
        let kits: Set = members.iter().filter(is_kit).collect();
        let known = self.known(real);
        let devices = known.without(known.iter().filter(is_kit).collect());
        let kit = dice.one_of(kits).filter(|_| dice.chance(50));
        let by = kit.unwrap_or(self.owner);
        if !members.contains(by) {
            return Ok(());
        }
        let who = dice.one_of(devices).expect("the first one");
        let back = match dice.chance(30) {
            true => dice.some_of(devices),
            false => Set::EMPTY,
        };
        let first = Action::DeviceRemove {
            device: real.id(who).clone(),
            last: real.heads(any_last(&real.history, here, who, dice)),
        };
        let ids = back.iter().map(|one| real.id(one).clone()).collect();
        let actions = self.store.removals(real.id(by), first, &ids);

        let (mut next, mut view) = (real.clone(), here);
        for action in &actions {
            let Action::DeviceRemove { device, last } = action else {
                return Err(format!("{action:?} is no removal"));
            };
            let act = Act::Remove {
                who: real.signer(device).ok_or("nobody is removed")?,
                last: real.places(last),
            };
            view = view.with(next.sign(by, view, act, NOW));
        }
        let after = Brain::of(&next.history, view);
        let preview = self.store.preview_all(real.id(by), &actions);
        let name = |signer| real.history.signer_name(signer);
        let what = format!("{} removes {}, back {back:?}", name(by), name(who));
        same_members(&next, &after, &preview).map_err(|e| format!("{what}, preview: {e}"))?;

        // "It refuses to sign if the one who signs, or this computer, would be out afterwards."
        if !after.belongs(by) || !after.belongs(self.owner) {
            return Ok(());
        }
        let expected = back.with(by).with(self.owner);
        let came_in = after.members().and(devices).without(members.or(expected));
        same(format!("came in, {what}"), came_in, Set::EMPTY)?;
        let more = after.counting().and(here).without(counting).iter();
        let whose: Set = more.map(|change| real.history.change(change).by).collect();
        let once_more = actions[1..].iter().filter_map(|action| match action {
            Action::DeviceRemove { device, .. } => real.signer(device),
            _ => None,
        });
        let once_more: Set = once_more.collect();
        same(format!("counts, {what}"), whose.and(once_more), Set::EMPTY)?;
        // Somebody else can have shut them out as well, but have let more of it count. Then they
        // stay out without another change, and more counts than before. The person has said what
        // counts of the first one, and that those in `back` are welcome.
        let others = whose.and(devices).without(once_more);
        let others = others.without(after.members().or(back).with(who));

        let secret = &real.holder(by).secret;
        let count = actions.len();
        let signed = self.store.write(|w| {
            let mut actions = actions.into_iter();
            actions.try_for_each(|action| match kit {
                Some(_) => w.add_as(secret, action).map(|_| ()),
                None => w.add(action).map(|_| ()),
            })
        });
        signed.map_err(|e| format!("{what}: {e}"))?;
        self.removals[0] += 1;
        self.removals[1] += usize::from(count > 1);
        self.removals[2] += usize::from(!others.is_empty());
        *real = next;
        self.arrived = self.arrived.or(view);
        same_store(real, self.arrived, &self.store).map_err(|e| format!("{what}: {e}"))
    }

    /// What the program shows to a person who chooses which changes of somebody count.
    fn choose(&self, real: &Real, dice: &mut Dice) -> Check {
        let known = self.known(real);
        let here = Brain::of(&real.history, self.arrived).here();
        let signer = dice.one_of(known).expect("the first ones");
        let by = dice.one_of(known).expect("the first ones");
        let time = dice.one_of(here).map_or(0, |change| real.time(change));
        let keep: Vec<Signer> = dice.shuffled(known).into_iter().take(2).collect();
        let keep_ids: Vec<_> = keep.iter().map(|one| real.id(*one)).collect();
        let (id, store) = (real.id(signer), &self.store);
        let copy = |until, keep: &[Signer]| last_to_count(real, here, signer, until, keep);
        let checks = [
            (
                "heads_until",
                store.heads_until(id, time),
                copy(Some(time), &[]),
            ),
            (
                "heads_for_removal",
                store.heads_for_removal(id, real.id(by)),
                copy(None, &[by]),
            ),
            (
                "last_to_count",
                store.last_to_count(id, None, &keep_ids),
                copy(None, &keep),
            ),
            (
                "last_to_count until",
                store.last_to_count(id, Some(time), &keep_ids),
                copy(Some(time), &keep),
            ),
        ];
        for (what, heads, expected) in checks {
            let name = real.history.signer_name(signer);
            let what = format!("{what} for {name}, by {by}, until {time}, keep {keep:?}");
            same(what, real.places(&heads), expected)?;
        }
        Ok(())
    }

    /// Look at the brain as if some things had not happened.
    fn look_back(&mut self, real: &Real, dice: &mut Dice) -> Check {
        let known = self.known(real);
        let signer = dice.one_of(known).expect("the first ones");
        let here = Brain::of(&real.history, self.arrived).here();
        let mut ends = BTreeMap::new();
        for who in dice.some_of(known).iter() {
            ends.insert(who, any_last(&real.history, here, who, dice));
        }
        let given = ends.iter();
        let given = given.map(|(who, last)| (real.id(*who).clone(), real.heads(*last)));
        self.store.read_as(real.id(signer), given.collect());
        let brain = read_as(real, here, signer, &ends);
        same_members(real, &brain, &self.store.state().membership)
            .map_err(|e| format!("read_as {signer} with the ends {ends:?}: {e}"))
    }
}

fn any_last(history: &History, here: Set, who: Signer, dice: &mut Dice) -> Set {
    let log = history.log(who).and(here);
    match dice.below(3) {
        0 => history.log_ends(log),
        1 => Set::EMPTY,
        _ => history.last_before(log, dice.one_of(log).into_iter().collect()),
    }
}

/// Something that a person can do.
fn anything(history: &mut History, here: Set, dice: &mut Dice) -> Act {
    let signers = history.signers().len();
    let is_known = |signer: &Signer| {
        *signer < 2 || here.iter().any(|change| history.brings_in(change, *signer))
    };
    let devices = (0..signers).filter(|s| is_known(s) && !history.is_kit(*s));
    let device = dice.one_of(devices.collect()).expect("the first one");
    match dice.below(10) {
        0 => Act::Save,
        1 => Act::Add(device),
        2 => Act::Add(history.device(&format!("N{signers}"))),
        3..=6 => Act::Remove {
            who: device,
            last: any_last(history, here, device, dice),
        },
        7 | 8 => {
            let mut old = history.all_kits(here);
            old.retain(|_| dice.chance(80));
            for (kit, last) in &mut old {
                *last = any_last(history, here, *kit, dice);
            }
            let kit = history.kit(&format!("K{signers}"));
            Act::NewKit { kit, old }
        }
        _ => Act::NewKey {
            key: 127 - signers,
            proof: true,
        },
    }
}

/// Rule 10: a store takes in no more changes than this that bring in the same one.
const MOST_ADDITIONS: usize = 10;

fn additions(history: &History, here: Set, signer: Signer) -> usize {
    let here = here.iter();
    here.filter(|change| history.brings_in(*change, signer))
        .count()
}

fn compare_stores(dice: &mut Dice, real: &mut Real, removals: &mut [usize; 3]) -> Check {
    let devices = real.history.signers().filter(|s| !real.history.is_kit(*s));
    let devices: Set = devices.collect();
    for _ in 0..2 {
        let owner = dice.one_of(devices).expect("the first one");
        let mut machine = Machine::new(real, owner);
        let mut rest = real.history.all();
        while !rest.is_empty() {
            let piece = match dice.chance(30) {
                true => rest,
                false => dice.some_of(rest),
            };
            rest = rest.without(piece);
            let forged = match dice.chance(50) {
                true => dice.some_of(real.history.all()),
                false => Set::EMPTY,
            };
            machine.receive(real, piece, forged, dice)?;
        }
        machine.open_again(real)?;
        for _ in 0..4 {
            machine.sign(real, dice)?;
            machine.choose(real, dice)?;
            machine.remove(real, dice)?;
        }
        machine.open_again(real)?;
        for _ in 0..4 {
            machine.look_back(real, dice)?;
        }
        for (all, new) in removals.iter_mut().zip(machine.removals) {
            *all += new;
        }
    }
    Ok(())
}

#[test]
fn stores_say_the_same_whatever_arrives_first() {
    let mut removals = [0; 3];
    // Files take much longer than everything else here.
    for seed in seeds().step_by(10) {
        let mut dice = Dice::new(seed as u64);
        let world = loop {
            let mut world = match dice.chance(25) {
                true => World::quarrel(&mut dice),
                false => World::random(&mut dice, &EVERYTHING),
            };
            for _ in 0..dice.below(6) {
                world.evil_change(&mut dice);
            }
            let history = &world.history;
            let mut signers = history.signers();
            if signers.all(|signer| additions(history, history.all(), signer) <= MOST_ADDITIONS) {
                break world;
            }
        };
        let mut real = Real::new(&world.history, dice.chance(50));
        if let Err(problem) = compare_stores(&mut dice, &mut real, &mut removals) {
            panic!("seed {seed}: {problem}\n{}", real.history);
        }
    }
    println!("removals, with more of them in one step, and with more that counts: {removals:?}");
}
