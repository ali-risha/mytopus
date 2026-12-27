//! Random quarrels between computers, and random answers of the person who gets the brain back.

use std::cell::Cell;
use std::collections::HashMap;

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::TestRunner;

use super::*;
use crate::graph::Graph;
use crate::op::Signed;
use crate::state::Entry;
use crate::store::{Incoming, Writer};

const NOW: i64 = 1_800_000_000_000;

/// What somebody does. The numbers say which computers are meant. Everybody can go on after they
/// were removed, even if they know it.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// The first one hears of everything that the second one knows.
    Hear(usize, usize),
    Save(usize),
    Add(usize),
    /// Somebody adds a computer that is there already.
    AddAgain(usize, usize),
    /// Somebody removes a computer, perhaps with the newest kit that they know.
    Remove(usize, usize, Part, bool),
    NewKit(usize),
}

/// How much of the log of a removed computer still counts.
#[derive(Debug, Clone, Copy)]
enum Part {
    All,
    Half,
    Nothing,
}

fn step() -> impl Strategy<Value = Step> {
    let one = 0..6_usize;
    let part = prop_oneof![Just(Part::All), Just(Part::Half), Just(Part::Nothing)];
    prop_oneof![
        5 => (one.clone(), one.clone()).prop_map(|(who, from)| Step::Hear(who, from)),
        2 => one.clone().prop_map(Step::Save),
        3 => one.clone().prop_map(Step::Add),
        1 => (one.clone(), one.clone()).prop_map(|(by, whom)| Step::AddAgain(by, whom)),
        5 => (one.clone(), one.clone(), part, prop::bool::weighted(0.1))
            .prop_map(|(by, whom, part, has_kit)| Step::Remove(by, whom, part, has_kit)),
        1 => one.prop_map(Step::NewKit),
    ]
}

struct Computer {
    key: SecretKey,
    graph: Graph,
    /// The places in [`World::all`] of the changes that it knows.
    known: BTreeSet<usize>,
}

struct World {
    vault: VaultId,
    /// Every change comes after everything that it names.
    all: Vec<(Signed, Entry)>,
    computers: Vec<Computer>,
    kits: Vec<SecretKey>,
}

impl World {
    fn sign(&mut self, on: usize, key: &SecretKey, signer: &DeviceId, action: Action) {
        // Otherwise two computers could sign the same change with a kit, down to the last letter.
        let now = NOW + self.all.len() as i64;
        let computer = &mut self.computers[on];
        let op = computer.graph.ends().next(signer, action, now);
        let signed = Signed::new(&self.vault, key, &op);
        let entry = Entry {
            id: signed.id(),
            op,
        };
        computer.graph.add(&signed, &entry);
        computer.known.insert(self.all.len());
        self.all.push((signed, entry));
    }

    fn act(&mut self, on: usize, action: Action) {
        let key = self.computers[on].key.clone();
        self.sign(on, &key, &key.public().id(), action);
    }

    fn step(&mut self, step: Step) {
        let count = self.computers.len();
        let (on, other) = match step {
            Step::Hear(on, other) | Step::AddAgain(on, other) | Step::Remove(on, other, ..) => {
                (on % count, other % count)
            }
            Step::Save(on) | Step::Add(on) | Step::NewKit(on) => (on % count, on % count),
        };
        let whom = self.computers[other].key.public();
        let is_known = self.computers[on].graph.signers.contains_key(&whom.id());
        match step {
            Step::Hear(..) => {
                let news = &self.computers[other].known - &self.computers[on].known;
                for place in news {
                    let (signed, entry) = &self.all[place];
                    self.computers[on].graph.add(signed, entry);
                    self.computers[on].known.insert(place);
                }
            }
            // Something that has nothing to do with members.
            Step::Save(_) => self.act(on, Action::Unknown),
            Step::Add(_) if count < 6 => {
                let key = SecretKey::generate();
                let action = Action::DeviceAdd {
                    key: key.public(),
                    name: format!("Computer {count}"),
                };
                self.act(on, action);
                let Computer { graph, known, .. } = &self.computers[on];
                let (graph, known) = (graph.clone(), known.clone());
                self.computers.push(Computer { key, graph, known });
            }
            Step::AddAgain(..) if on != other && is_known => {
                let name = format!("Computer {other}");
                self.act(on, Action::DeviceAdd { key: whom, name });
            }
            Step::Remove(_, _, part, has_kit) if on != other && is_known => {
                let mut known = self.computers[on]
                    .known
                    .iter()
                    .map(|place| &self.all[*place]);
                let log: Vec<&OpId> = known
                    .by_ref()
                    .filter(|(_, entry)| entry.op.dev == whom.id())
                    .map(|(_, entry)| &entry.id)
                    .collect();
                let last = match part {
                    Part::All => log.last(),
                    Part::Half => log.get(log.len() / 2),
                    Part::Nothing => None,
                };
                let last: Heads = last.into_iter().map(|id| (*id).clone()).collect();
                let action = removal(&whom.id(), last);
                let signers = &self.computers[on].graph.signers;
                let mut kits = self.kits.iter().rev();
                let kit = kits.find(|kit| signers.contains_key(&kit.public().kit_id()));
                match kit.cloned() {
                    Some(kit) if has_kit => self.sign(on, &kit, &kit.public().kit_id(), action),
                    _ => self.act(on, action),
                }
            }
            Step::NewKit(_) => {
                let kit = SecretKey::generate();
                let Computer { graph, .. } = &self.computers[on];
                let mut heads = graph.ends().heads();
                let old = graph.signers.iter().filter(|(_, signer)| signer.is_kit);
                let old = old.map(|(id, _)| (id.clone(), heads.remove(id).unwrap_or_default()));
                let action = Action::RecoverySet {
                    key: kit.public(),
                    proof: recovery_proof(&self.vault, &kit),
                    old: old.collect(),
                };
                self.act(on, action);
                self.kits.push(kit);
            }
            _ => {}
        }
    }

    fn arrive(&self, store: &mut Store) {
        let ops = self.all.iter().map(|(signed, _)| signed.clone()).collect();
        let blobs = HashMap::new();
        let ingested = store.ingest(Incoming { ops, blobs }).unwrap();
        assert_eq!(ingested.refused, 0);
        assert_eq!(store.entries().count(), self.all.len());
    }
}

/// The answers of the person follow from `gone` and `back`. Returns whether somebody is in again who
/// was out.
fn check(before: &[Step], later: &[Step], gone: u8, back: u8) -> Result<bool, TestCaseError> {
    let dir = tempfile::tempdir().unwrap();
    let (first, kit) = (SecretKey::generate(), SecretKey::generate());
    let key = VaultKey::generate();
    let genesis = SignedGenesis::new(&first, "Computer 0", &kit, key.id(), NOW);
    let mut store = Store::create(dir.path(), SecretKey::generate(), &genesis).unwrap();
    store.set_clock(|| NOW + 1000);
    let mut world = World {
        vault: store.vault().clone(),
        all: Vec::new(),
        computers: vec![Computer {
            key: first,
            graph: Graph::new(store.genesis()),
            known: BTreeSet::new(),
        }],
        kits: vec![kit],
    };
    // Four computers know each other before the trouble begins.
    (0..3).for_each(|_| world.step(Step::Add(0)));
    (1..4).for_each(|other| world.step(Step::Hear(other, 0)));
    before.iter().for_each(|step| world.step(*step));
    world.arrive(&mut store);
    let Some(kit) = world.kits.iter().find(|kit| kit_fits(&store, kit)) else {
        return Ok(false);
    };
    let kit = kit.clone();

    let shown = Shown::new(&store, Report::default());
    let was_in = |id: &DeviceId| shown.membership.belongs(id);
    let mut answers = Answers {
        computer: "New".into(),
        ..Answers::default()
    };
    let out = shown.computers.iter().filter(|id| !was_in(id));
    let out: Vec<&DeviceId> = out.chain(&shown.removed).collect();
    if back >= 50 && !out.is_empty() {
        let two = [back % 16, back / 16].map(|number| usize::from(number) % out.len());
        answers.back.extend(two.map(|number| out[number].clone()));
    }
    for (number, id) in shown.computers.iter().enumerate() {
        if gone >> (number % 8) & 1 == 1 && !answers.back.contains(id) {
            answers.gone.insert(id.clone());
        }
    }
    if gone < 200 {
        // Most people know that somebody has to go if another one has to come back.
        for id in answers.back.clone() {
            let out = shown.membership.members[&id].out.iter();
            let by = out.map(|reason| &reason.by.by);
            let by = by.filter(|by| shown.computers.contains(*by) && !answers.back.contains(*by));
            answers.gone.extend(by.cloned());
        }
    }
    let known = shown.membership.members.keys();
    let kept = known.filter(|id| was_in(id) || answers.back.contains(*id));
    let kept = kept.filter(|id| !answers.gone.contains(*id));
    let mut wanted: BTreeSet<DeviceId> = kept.cloned().collect();
    wanted.insert(store.me().clone());

    let is_right = shown.plan(&store, &kit, &answers).is_right;
    prop_assert!(
        is_right || !answers.back.is_empty(),
        "nobody was to come back"
    );
    if !is_right {
        return Ok(false);
    }

    // Others go on while the person thinks.
    let count = world.all.len();
    later.iter().for_each(|step| world.step(*step));
    world.arrive(&mut store);
    if !kit_fits(&store, &kit) {
        // Whoever is out can still shut out others, and so this kit, unless it is the first one.
        return Ok(false);
    }
    let plan = shown.plan(&store, &kit, &answers);
    let expected: BTreeSet<DeviceId> = plan.membership.active().map(|(id, _)| id.clone()).collect();
    if !plan.is_right || expected != wanted {
        // Then the person has to look once more. A lost computer can't bring that about, and neither
        // can somebody whom it has added, or a kit that it has made.
        let kits = &shown.membership.kits;
        let has_a_word =
            |by: &DeviceId| wanted.contains(by) || kits.get(by).is_some_and(|kit| kit.made.counts);
        let news = world.all[count..].iter().map(|(_, entry)| &entry.op);
        let mut news = news.filter(|op| op.action.is_membership());
        let is_from_them = news.any(|op| has_a_word(&op.dev));
        prop_assert!(is_from_them, "a lost computer has got in the way");
        return Ok(false);
    }
    let actions = plan.actions;
    let sign = |w: &mut Writer| -> Result<(), StoreError> {
        actions
            .iter()
            .try_for_each(|action| w.add_as(&kit, action.clone()).map(|_| ()))
    };
    store.write(sign).unwrap();
    let now = &store.state().membership;
    let active: BTreeSet<DeviceId> = now.active().map(|(id, _)| id.clone()).collect();
    prop_assert_eq!(&active, &wanted);
    for Entry { id, op } in store.entries() {
        let is_by_kit = now.kits.contains_key(&op.dev);
        let is_new = now.counts(id) && !shown.membership.counts(id);
        let is_known = shown.membership.members.contains_key(&op.dev);
        let has_a_word = wanted.contains(&op.dev);
        prop_assert!(!is_new || !is_known || has_a_word, "{:?}", op);
        if let Some(planned) = (!is_by_kit).then(|| plan.membership.counts(id)) {
            prop_assert_eq!(planned, now.counts(id), "the preview was wrong: {:?}", op);
        }
    }
    Ok(answers.back.iter().any(|id| wanted.contains(id)))
}

/// Exactly these belong after a recovery: the computers that were in and are not lost, those that the
/// person has brought back, and the new one. And of the others whom the person knew, nothing begins
/// to count. In at least so many cases, somebody has to be in again.
fn check_many(cases: u32, at_least: u32) {
    let config = ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let before = vec(step(), 1..20);
    let later = vec(step(), 0..6);
    let count = Cell::new(0);
    let all = (before, later, any::<u8>(), any::<u8>());
    let result = TestRunner::new(config).run(&all, |(before, later, gone, back)| {
        let is_somebody_back = check(&before, &later, gone, back)?;
        count.set(count.get() + u32::from(is_somebody_back));
        Ok(())
    });
    if let Err(error) = result {
        panic!("{error}");
    }
    let count = count.get();
    assert!(count >= at_least, "only {count} cases have shown much");
}

#[test]
fn exactly_those_belong_whom_the_person_wants() {
    check_many(64, 0);
}

#[test]
#[ignore = "takes minutes"]
fn exactly_those_belong_whom_the_person_wants_in_many_more_cases() {
    check_many(5_000, 500);
}

/// A computer that is out adds another one while the person thinks. That one removes the first
/// computer, and so everybody whom the first one had added.
#[test]
fn a_lost_computer_does_not_get_in_the_way() {
    use Part::*;
    use Step::*;
    let before = [Remove(3, 2, All, false), Add(5), Remove(2, 1, Half, false)];
    let later = [
        Hear(3, 4),
        Add(2),
        Remove(5, 0, Nothing, false),
        Hear(4, 5),
        Hear(3, 2),
    ];
    // The keys are different every time, and so are the computers that the answers mean.
    for _ in 0..10 {
        check(&before, &later, 57, 13).unwrap();
    }
}
