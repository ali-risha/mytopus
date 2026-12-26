//! Several honest computers that hear of things at different times, and a thief who has stolen some of
//! them and knows everything that is in the storage.
//!
//! What has to be true at any time: nobody who is out has a vault key that is used for new files, and
//! once everything that is hostile was removed, nothing hostile counts. And in the end, the person
//! can put an end to it with one kit or one computer that nobody has shut out.

use std::collections::{BTreeMap, BTreeSet};

use mytopus_core::membership::{Epoch, Membership};

use crate::history::{A, History, K0, Random, Set, What, has, numbers, one};
use crate::slow::Slow;

/// A vault key, by the number of the change that announces it. Nothing for the first one.
type Key = Option<usize>;

struct Theft {
    random: Random,
    history: History,
    /// What each honest computer knows, also after somebody has stolen it.
    known: BTreeMap<usize, Set>,
    /// Who has a vault key.
    holders: BTreeMap<Key, BTreeSet<usize>>,
    /// To whom an honest computer gave a key, and what that computer knew then.
    given: Vec<(Key, usize, Set)>,
    /// Devices and kits that the thief has, and what they had signed until then.
    stolen: BTreeMap<usize, Set>,
    /// Devices and kits that the thief has made.
    hostile: BTreeSet<usize>,
    kits: Vec<usize>,
    /// How often a kit is stolen, and how often the person does not know since when, in percent.
    kit_theft: usize,
    careless: usize,
}

/// How often something was tried.
#[derive(Default)]
pub struct Counts {
    pub kit_decided: usize,
    pub computer_decided: usize,
    pub key_of_somebody_out: usize,
}

pub fn announcement(epoch: &Epoch) -> Key {
    let proof = epoch.proof.as_ref()?;
    Some(proof.strip_prefix("proof ").unwrap().parse().unwrap())
}

impl Theft {
    fn new(seed: u64) -> Self {
        let mut random = Random(seed);
        Self {
            kit_theft: random.pick(&[0, 0, 40]).unwrap(),
            careless: random.pick(&[0, 30]).unwrap(),
            random,
            history: History::new(),
            known: BTreeMap::from([(A, 0)]),
            holders: BTreeMap::from([(None, BTreeSet::from([A, K0]))]),
            given: Vec::new(),
            stolen: BTreeMap::new(),
            hostile: BTreeSet::new(),
            kits: vec![K0],
        }
    }

    fn is_honest(&self, signer: usize) -> bool {
        !self.stolen.contains_key(&signer) && !self.hostile.contains(&signer)
    }

    /// The honest computers that nobody has stolen.
    fn honest(&self) -> Vec<usize> {
        let computers = self.known.keys().copied();
        computers
            .filter(|computer| self.is_honest(*computer))
            .collect()
    }

    fn compute(&mut self, known: Set) -> Membership {
        self.history.compute(known, &mut self.random)
    }

    fn belongs(&self, real: &Membership, signer: usize) -> bool {
        real.belongs(&self.history.signers[signer].id)
    }

    fn all_that_belong(&self, real: &Membership) -> Vec<usize> {
        let signers = 0..self.history.signers.len();
        signers
            .filter(|signer| self.belongs(real, *signer))
            .collect()
    }

    fn is_member(&mut self, computer: usize) -> bool {
        let real = self.compute(self.known[&computer]);
        self.belongs(&real, computer)
    }

    /// An honest computer signs something, with its own key or with that of a kit.
    fn act(&mut self, computer: usize, author: usize, what: What) -> Option<usize> {
        let known = self.known[&computer];
        let seen = self.history.tips(known) | self.history.ends(author, known);
        if !self.history.may_sign(author, seen) {
            return None;
        }
        let at = self.time();
        let number = self.history.act(author, known, at, what);
        self.known.insert(computer, known | one(number));
        Some(number)
    }

    /// The clocks don't agree.
    fn time(&mut self) -> i64 {
        i64::try_from(self.history.changes.len() + self.random.below(10)).unwrap()
    }

    /// Take in more changes, then do with the vault keys what the program does.
    fn sync(&mut self, computer: usize, more: Set) {
        let known = self.known[&computer] | self.history.with_past(more);
        self.known.insert(computer, known);
        for _ in 0..2 {
            let known = self.known[&computer];
            let real = self.compute(known);
            if !self.belongs(&real, computer) {
                return;
            }
            let all = self.all_that_belong(&real);
            let mut has_clean_one = false;
            for epoch in &real.epochs {
                let key = announcement(epoch);
                let holders = self.holders.get_mut(&key).unwrap();
                if holders.contains(&computer) {
                    has_clean_one |= epoch.is_clean;
                    holders.extend(&all);
                    self.given
                        .extend(all.iter().map(|holder| (key, *holder, known)));
                }
            }
            if has_clean_one {
                return;
            }
            let number = self.history.changes.len();
            let number = self.act(computer, computer, What::NewKey(number));
            self.holders.insert(number, BTreeSet::from([computer]));
        }
        panic!("a new key is not clean at once");
    }

    fn step(&mut self) {
        let all = self.history.all();
        let honest = self.honest();
        let me = self.random.pick(&honest).unwrap();
        let other = self.random.pick(&honest).unwrap();
        let stolen: Vec<usize> = self.stolen.keys().copied().collect();
        let stolen = self.random.pick(&stolen);
        let kits: Vec<usize> = self
            .kits
            .iter()
            .copied()
            .filter(|kit| self.is_honest(*kit))
            .collect();
        let kit = self.random.pick(&kits);
        match (self.random.below(100), stolen) {
            (0..30, _) => {
                let percent = self.random.pick(&[100, 50]).unwrap();
                let more = self.random.some(all, percent);
                self.sync(me, more);
            }
            (30..42, _) => {
                self.act(me, me, What::Save);
            }
            (42..50, _) if self.known.len() < 7 => self.add_computer(me),
            (50..55, _) if honest.len() > 1 => {
                // Somebody steals a computer, or finds the paper with the kit.
                let is_kit = self.random.percent(self.kit_theft);
                let stolen = kit.filter(|_| is_kit).unwrap_or(other);
                self.stolen.insert(stolen, self.history.log(stolen));
            }
            (55..57, _) => {
                // A backup comes back. What this computer signs next is on a second branch.
                let part = self.random.some(self.known[&me], 50);
                self.known.insert(me, self.history.with_past(part));
            }
            (57..70, Some(stolen)) => self.remove(me, me, stolen),
            (70..74, _) if other != me && self.is_member(me) => {
                // An old computer goes. Nobody knows what it did last.
                self.remove(me, me, other);
            }
            (74..80, Some(stolen)) if kit.is_some() => self.remove(me, kit.unwrap(), stolen),
            (80..84, _) if self.is_member(me) => self.new_kit(me),
            (84..100, Some(_)) => self.attack(),
            _ => {}
        }
    }

    fn add_computer(&mut self, by: usize) {
        if !self.is_member(by) {
            return;
        }
        let new = self.history.signer(false);
        self.act(by, by, What::Add(new));
        self.known.insert(new, self.known[&by]);
        self.sync(by, 0);
    }

    /// What the person says that still counts: normally everything from before the theft.
    fn last(&mut self, known: Set, whom: usize) -> Set {
        let before = match self.stolen.get(&whom) {
            Some(before) if !self.random.percent(self.careless) => *before,
            _ => Set::MAX,
        };
        self.history.ends(whom, known & before)
    }

    fn remove(&mut self, computer: usize, author: usize, whom: usize) {
        if !self.history.signers[whom].is_kit {
            let last = self.last(self.known[&computer], whom);
            self.act(computer, author, What::Remove(whom, last));
        }
    }

    fn new_kit(&mut self, computer: usize) {
        let known = self.known[&computer];
        let mut old = Vec::new();
        for kit in self.history.known(known) {
            if self.history.signers[kit].is_kit {
                let is_hostile = self.hostile.contains(&kit);
                let last = if is_hostile { 0 } else { self.last(known, kit) };
                old.push((kit, last));
            }
        }
        let new = self.history.signer(true);
        self.act(computer, computer, What::NewKit(new, old));
        self.kits.push(new);
    }

    /// The thief signs what they like, as if they had seen what they like.
    fn attack(&mut self) {
        let all = self.history.all();
        let known = self.history.known(all);
        let (kits, devices): (Vec<usize>, Vec<usize>) = known
            .iter()
            .partition(|signer| self.history.signers[**signer].is_kit);
        let thieves: Vec<usize> = known.into_iter().filter(|s| !self.is_honest(*s)).collect();
        let Some(author) = self.random.pick(&thieves) else {
            return;
        };
        let own = self.history.log(author);
        let past = self.random.some(own, 50);
        let past = if self.random.percent(50) { past } else { own };
        let prev = self.history.ends(author, self.history.along_log(past));
        let percent = self.random.pick(&[0, 10, 90]).unwrap();
        let mut seen = self.random.some(all & !own, percent);
        if !self.history.may_sign(author, prev | seen) {
            let added = numbers(self.history.signers[author].added & !own);
            let Some(added) = self.random.pick(&added.collect::<Vec<_>>()) else {
                return;
            };
            seen |= one(added);
        }
        let device = self.random.pick(&devices).unwrap();
        let is_kit = self.history.signers[author].is_kit;
        let what = match self.random.below(100) {
            0..12 => What::Add(self.accomplice(false)),
            12..25 => What::Add(device),
            25..75 => What::Remove(device, self.random.some(self.history.log(device), 30)),
            75..90 => {
                let new = match self.random.percent(70) {
                    true => self.accomplice(true),
                    false => self.random.pick(&kits).unwrap(),
                };
                let mut old = Vec::new();
                for kit in kits.into_iter().filter(|kit| *kit != new) {
                    if self.random.percent(60) {
                        old.push((kit, self.random.some(self.history.log(kit), 30)));
                    }
                }
                What::NewKit(new, old)
            }
            90..95 if !is_kit => What::NewKey(self.history.changes.len()),
            _ if !is_kit => What::Save,
            _ => return,
        };
        let at = i64::try_from(self.random.below(60)).unwrap();
        let is_key = matches!(what, What::NewKey(_));
        let number = self.history.sign(author, prev, seen, at, what);
        if is_key {
            self.holders.insert(Some(number), BTreeSet::from([author]));
        }
    }

    fn accomplice(&mut self, is_kit: bool) -> usize {
        let new = self.history.signer(is_kit);
        self.hostile.insert(new);
        new
    }

    /// The changes that honest people have signed.
    fn honest_changes(&self) -> Set {
        let signers = 0..self.history.signers.len();
        let honest = signers.filter(|signer| !self.hostile.contains(signer));
        honest.fold(0, |all, signer| {
            all | match self.stolen.get(&signer) {
                Some(before) => *before,
                None => self.history.log(signer),
            }
        })
    }

    /// What has to be true for somebody who knows this.
    fn check(&mut self, known: Set, counts: &mut Counts) {
        let real = self.compute(known);
        self.check_that_removals_work(known, &real);
        for (key, holder, giver_knew) in &self.given {
            if giver_knew & !known != 0 || self.belongs(&real, *holder) {
                continue;
            }
            let mut epochs = real.epochs.iter();
            if let Some(epoch) = epochs.find(|epoch| announcement(epoch) == *key) {
                counts.key_of_somebody_out += 1;
                assert!(!epoch.is_clean, "{holder} is out and has the key {key:?}");
            }
        }
    }

    /// If honest people have removed all that is hostile, and none of them took that back, then
    /// nothing hostile counts.
    fn check_that_removals_work(&self, known: Set, real: &Membership) {
        let slow = Slow::new(&self.history, known);
        let honest = self.honest_changes();
        let removals: Vec<usize> = slow.cuts().filter(|cut| has(honest, *cut)).collect();
        let hit = removals.iter().fold(0, |hit, cut| hit | slow.hits(*cut));
        let standing = slow.standing(hit);
        for (thief, before) in &self.stolen {
            let is_good = |cut: &usize| {
                let names = &self.history.changes[*cut].names;
                let mut last = names.iter().filter(|(whom, _)| whom == thief);
                has(standing, *cut)
                    && slow.names(*cut, *thief)
                    && last.all(|(_, last)| self.history.along_log(*last) & !before == 0)
            };
            let did_nothing = self.history.log(*thief) & known & !before == 0;
            let is_harmless = did_nothing && !self.belongs(real, *thief);
            if !removals.iter().any(is_good) && !is_harmless {
                return;
            }
        }
        for change in numbers(known & !honest) {
            let id = &self.history.changes[change].entry.id;
            assert!(!real.counts(id), "the hostile change {change} counts");
        }
        for signer in self.all_that_belong(real) {
            assert!(self.is_honest(signer), "{signer} is hostile and belongs");
        }
    }

    /// Whether this one was brought in by honest people, without anything that is hit.
    fn has_own_ground(&self, signer: usize, hit: Set) -> bool {
        let signer = &self.history.signers[signer];
        let standing = Slow::new(&self.history, self.honest_changes()).standing(hit);
        signer.is_first || signer.added & standing != 0
    }

    /// The person uses a kit that nobody has shut out on a new computer, which may not have heard of
    /// everything. They remove all that was stolen, from before the theft.
    fn decide_with_a_kit(&mut self, counts: &mut Counts) {
        let kits = self.kits.clone();
        let kit = self.random.pick(&kits).unwrap();
        let is_stolen = |signer: &usize| self.history.signers[*signer].is_kit;
        if self.stolen.keys().any(is_stolen) {
            return;
        }
        let new = self.history.signer(false);
        let part = self.random.some(self.history.all(), 50);
        self.known.insert(new, self.history.with_past(part));
        let known = self.history.known(self.known[&new]);
        if !known.contains(&kit) || !self.stolen.keys().all(|thief| known.contains(thief)) {
            return;
        }
        for thief in self.stolen.keys().copied().collect::<Vec<_>>() {
            self.remove(new, kit, thief);
        }
        for _ in 0..3 {
            self.attack();
        }
        let all = Slow::new(&self.history, self.history.all());
        let hit = all.cuts().fold(0, |hit, cut| hit | all.hits(cut));
        if all.cuts().any(|cut| all.names(cut, kit)) || !self.has_own_ground(kit, hit) {
            return;
        }
        counts.kit_decided += 1;
        self.check_that_honest_ones_are_back();
    }

    /// A computer that nobody has shut out and that has heard of everything removes all that is
    /// hostile, and makes a new kit if there is a hostile one.
    fn decide_with_a_computer(&mut self, counts: &mut Counts) {
        let all = self.history.all();
        let slow = Slow::new(&self.history, all);
        let hit = slow.cuts().fold(0, |hit, cut| hit | slow.hits(cut));
        // Not one that is only here because of something that a thief did. It would take away the
        // ground on which it stands.
        let is_free = |computer: &usize| {
            let is_named = slow.cuts().any(|cut| slow.names(cut, *computer));
            !is_named && self.has_own_ground(*computer, hit)
        };
        let mut good = self.honest();
        good.retain(is_free);
        let Some(computer) = self.random.pick(&good) else {
            return;
        };
        self.known.insert(computer, all);
        let known = self.history.known(all);
        let hostile = known.into_iter().filter(|signer| !self.is_honest(*signer));
        let mut has_hostile_kit = false;
        for signer in hostile.collect::<Vec<_>>() {
            has_hostile_kit |= self.history.signers[signer].is_kit;
            self.stolen.entry(signer).or_insert(0);
            self.remove(computer, computer, signer);
        }
        if has_hostile_kit {
            self.new_kit(computer);
        }
        counts.computer_decided += 1;
        self.check_that_honest_ones_are_back();
        self.check_that_all_use_one_key();
    }

    /// Everything counts that honest people did, apart from what they have shut out themselves.
    fn check_that_honest_ones_are_back(&mut self) {
        let all = self.history.all();
        let real = self.compute(all);
        let honest = self.honest_changes();
        let slow = Slow::new(&self.history, honest);
        let whole = Slow::new(&self.history, all);
        let hit = slow.cuts().fold(0, |hit, cut| hit | whole.hits(cut));
        let standing = slow.standing(hit);
        for change in numbers(standing) {
            let id = &self.history.changes[change].entry.id;
            assert!(real.counts(id), "the honest change {change} does not count");
        }
        for (number, signer) in self.history.signers.iter().enumerate() {
            let is_brought_in = signer.is_first || signer.added & standing != 0;
            let is_named = slow.cuts().any(|cut| slow.names(cut, number));
            if self.is_honest(number) && !signer.is_kit && is_brought_in && !is_named {
                assert!(
                    real.belongs(&signer.id),
                    "the honest device {number} is out"
                );
            }
        }
    }

    /// When everybody has heard of everything, all that belong use the same key.
    fn check_that_all_use_one_key(&mut self) {
        for _ in 0..3 {
            for computer in self.honest() {
                self.sync(computer, self.history.all());
            }
        }
        let real = self.compute(self.history.all());
        let inside = self.all_that_belong(&real);
        let mut used = BTreeSet::new();
        for computer in self.honest() {
            assert_eq!(self.known[&computer], self.history.all());
            if inside.contains(&computer) {
                let has = |epoch: &Epoch| self.holders[&announcement(epoch)].contains(&computer);
                let mut epochs = real.epochs.iter();
                let current = epochs.rfind(|epoch| epoch.is_clean && has(epoch));
                used.insert(announcement(current.expect("a clean key")));
            }
        }
        assert!(used.len() <= 1, "the computers use different keys");
        for key in used {
            assert!(inside.iter().all(|one| self.holders[&key].contains(one)));
        }
    }
}

/// One story from the beginning to the end.
pub fn tell(seed: u64, counts: &mut Counts) {
    let mut theft = Theft::new(seed);
    let steps = theft.random.pick(&[15, 30, 45]).unwrap();
    for _ in 0..steps {
        let before = theft.known.clone();
        theft.step();
        let known: BTreeSet<Set> = theft.known.values().copied().collect();
        let known = known
            .into_iter()
            .filter(|known| !before.values().any(|set| set == known));
        for known in known.chain([theft.history.all()]).collect::<Vec<_>>() {
            theft.check(known, counts);
        }
    }
    theft.careless = 0;
    match theft.random.percent(50) {
        true => theft.decide_with_a_kit(counts),
        false => theft.decide_with_a_computer(counts),
    }
}
