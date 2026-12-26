//! Random histories: people who add, lose, copy, remove and restore computers, and thieves who sign
//! whatever they like.

use std::collections::BTreeMap;
use std::fmt;

use super::reference::{
    Act, Brain, Change, FIRST_DEVICE, FIRST_KEY, FIRST_KIT, History, Key, Signer,
};
use super::set::Set;

/// Random numbers that are the same for the same seed on every computer (SplitMix64).
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % end as u64) as usize
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub fn one_of(&mut self, set: Set) -> Option<usize> {
        let count = set.len();
        (count > 0).then(|| {
            let place = self.below(count);
            set.iter().nth(place).expect("there are more than that")
        })
    }

    /// Few of them, many of them, or about half.
    pub fn some_of(&mut self, set: Set) -> Set {
        let percent = [5, 25, 50, 75, 95][self.below(5)];
        set.iter().filter(|_| self.chance(percent)).collect()
    }

    /// All of them in any order.
    pub fn shuffled(&mut self, set: Set) -> Vec<usize> {
        let mut order: Vec<usize> = set.iter().collect();
        for place in (1..order.len()).rev() {
            order.swap(place, self.below(place + 1));
        }
        order
    }
}

/// A computer in the hands of the person.
#[derive(Debug, Clone, Copy)]
pub struct Computer {
    pub signer: Signer,
    /// The changes that are on it.
    pub view: Set,
    /// The vault keys that are on it.
    pub keys: Set,
}

/// An honest computer that knew these changes gave a key to all of these.
#[derive(Debug, Clone, Copy)]
pub struct HandOver {
    pub view: Set,
    pub key: Key,
    pub to: Set,
}

/// How the person says which changes of somebody are the last ones that count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Last {
    /// Not at all, so the program chooses.
    WithoutChoice,
    /// Knows exactly what the thief did.
    BeforeTheTheft,
    /// Remembers something, but maybe wrong.
    Any,
}

/// What may happen in a history.
#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub steps: usize,
    /// At most so many computers fall into the hands of a thief.
    pub thefts: usize,
    /// A thief can also get a kit, an old one or the newest.
    pub kits_are_stolen: bool,
    /// The person removes something: a thief, or also a computer that nobody has stolen.
    pub removals: bool,
    pub honest_are_removed: bool,
    /// The person makes new kits.
    pub new_kits: bool,
    /// Before that, the computer hears of everything that was signed with the old ones, and right
    /// after it, all others hear of the new one.
    pub kits_wait_for_news: bool,
}

/// Everything that can happen.
pub const EVERYTHING: Plan = Plan {
    steps: 30,
    thefts: 2,
    kits_are_stolen: true,
    removals: true,
    honest_are_removed: true,
    new_kits: true,
    kits_wait_for_news: false,
};

/// More would only make a failure harder to read.
const MOST_SIGNERS: usize = 24;

#[derive(Debug, Clone)]
pub struct World {
    pub history: History,
    /// Some of them may be out, and some may exist twice.
    pub computers: Vec<Computer>,
    /// The kits that the person has on paper.
    pub papers: Set,
    /// The computers and kits of the person whose keys a thief has.
    pub stolen: Set,
    /// All devices and kits whose keys a thief has: the stolen ones, and those that thieves made
    /// themselves. A thief knows every change at once.
    pub thieves: Set,
    /// What a thief signed.
    pub evil: Set,
    /// What everybody can get from the storage.
    pub storage: Set,
    /// The vault keys that lie in the storage for each signer.
    keys_for: BTreeMap<Signer, Set>,
    pub hand_overs: Vec<HandOver>,
    next_key: Key,
}

/// What honest computers do.
impl World {
    /// The computer A, and the kit K0 on paper.
    pub fn new() -> Self {
        let first = Computer {
            signer: FIRST_DEVICE,
            view: Set::EMPTY,
            keys: Set::one(FIRST_KEY),
        };
        let mut world = Self {
            history: History::new("A", "K0"),
            computers: vec![first],
            papers: Set::one(FIRST_KIT),
            stolen: Set::EMPTY,
            thieves: Set::EMPTY,
            evil: Set::EMPTY,
            storage: Set::EMPTY,
            keys_for: BTreeMap::new(),
            hand_overs: Vec::new(),
            next_key: FIRST_KEY + 1,
        };
        world.hand_over(0);
        world
    }

    pub fn brain(&self, computer: usize) -> Brain<'_> {
        Brain::of(&self.history, self.computers[computer].view)
    }

    /// Sign as the program does, whether that is allowed or not.
    pub fn sign_as(&mut self, computer: usize, by: Signer, act: Act) -> usize {
        let view = self.computers[computer].view;
        let change = self.history.as_the_program_signs(by, view, act);
        let place = self.history.push(change);
        assert!(
            !self.history.is_refused(place),
            "the program signs only what everybody takes in"
        );
        self.computers[computer].view = view.with(place);
        place
    }

    /// Sign with the key of the computer. "A device that is out signs nothing with its own key."
    pub fn sign(&mut self, computer: usize, act: Act) -> Option<usize> {
        let signer = self.computers[computer].signer;
        let belongs = self.brain(computer).belongs(signer);
        belongs.then(|| self.sign_as(computer, signer, act))
    }

    /// Sign with a kit that belongs. Every computer can do that, "also one that is out".
    pub fn sign_with_kit(&mut self, computer: usize, kit: Signer, act: Act) -> Option<usize> {
        let belongs = self.brain(computer).belongs(kit);
        belongs.then(|| self.sign_as(computer, kit, act))
    }

    /// The last changes of somebody that count, if the person says it like this on a computer.
    pub fn last(
        &self,
        computer: usize,
        who: Signer,
        by: Signer,
        last: Last,
        dice: &mut Dice,
    ) -> Set {
        let view = self.computers[computer].view;
        let log = view.and(self.history.log(who));
        match last {
            Last::WithoutChoice => {
                let me = self.computers[computer].signer;
                self.history.last_without_choice(view, who, &[by, me])
            }
            Last::BeforeTheTheft => self.history.last_before(log, self.evil),
            Last::Any => {
                let first_bad = dice.one_of(log).into_iter().collect();
                self.history.last_before(log, first_bad)
            }
        }
    }

    /// Add a further computer with a code. "The new device is only ready when it has all" that the
    /// old one knows.
    pub fn pair(&mut self, computer: usize) -> Option<usize> {
        let signer = self.computers[computer].signer;
        self.brain(computer).belongs(signer).then_some(())?;
        let new = self.new_device();
        self.sign(computer, Act::Add(new))?;
        self.hand_over(computer);
        let view = self.computers[computer].view;
        Some(self.put_into_service(new, view, new))
    }

    /// Restore the brain on a computer that has nothing but a kit and what the storage shows. "The
    /// new computer removes the lost ones and adds itself, and signs both with the recovery key."
    pub fn recover(&mut self, kit: Signer, storage: Set, lost: Set) -> Option<usize> {
        let storage = self.history.taken_in(storage);
        let kit_belongs = Brain::of(&self.history, storage).belongs(kit);
        kit_belongs.then_some(())?;
        let members = Brain::of(&self.history, storage).members();
        let keep: Vec<Signer> = members.without(lost).iter().collect();
        let new = self.new_device();
        let computer = self.put_into_service(new, storage, kit);
        for who in lost.iter() {
            let view = self.computers[computer].view;
            let last = self.history.last_without_choice(view, who, &keep);
            self.sign_as(computer, kit, Act::Remove { who, last });
        }
        self.sign_as(computer, kit, Act::Add(new));
        Some(computer)
    }

    fn put_into_service(&mut self, signer: Signer, view: Set, keys_of: Signer) -> usize {
        let keys = self.keys_for(keys_of);
        self.computers.push(Computer { signer, view, keys });
        self.computers.len() - 1
    }

    /// Make a new kit in place of these ones, each with the last changes of it that count.
    pub fn new_kit(&mut self, computer: usize, old: Vec<(Signer, Set)>) -> Option<Signer> {
        let signer = self.computers[computer].signer;
        self.brain(computer).belongs(signer).then_some(())?;
        let kit = self.new_paper();
        self.sign(computer, Act::NewKit { kit, old })?;
        self.papers = self.papers.with(kit);
        Some(kit)
    }

    fn count(&self, kits: bool) -> usize {
        let signers = self.history.signers();
        signers.filter(|s| self.history.is_kit(*s) == kits).count()
    }

    pub fn new_device(&mut self) -> Signer {
        // Without the K, which is for kits.
        let letter = "ABCDEFGHIJLMNOPQRSTUVWXYZ".chars().nth(self.count(false));
        let letter = letter.expect("there are not that many computers");
        self.history.device(&letter.to_string())
    }

    pub fn new_paper(&mut self) -> Signer {
        self.history.kit(&format!("K{}", self.count(true)))
    }

    fn has_room(&self) -> bool {
        self.history.signers().len() < MOST_SIGNERS
    }

    fn keys_for(&self, signer: Signer) -> Set {
        self.keys_for.get(&signer).copied().unwrap_or_default()
    }

    /// Exchange with the storage: take in what arrives, make a new vault key if there is no clean
    /// one, give all keys to everybody who belongs, and send what is new.
    pub fn sync(&mut self, computer: usize, arrives: Set) {
        let Computer { signer, view, keys } = self.computers[computer];
        let view = self.history.taken_in(view.or(arrives));
        let keys = keys.or(self.keys_for(signer));
        self.computers[computer] = Computer { signer, view, keys };
        let brain = self.brain(computer);
        if !brain.belongs(signer) {
            // "It gets no keys and sends no contents. But it still sends the changes about members
            // that are not in the storage yet [...] and what they have seen."
            let is_about_members = |change: &usize| self.history.change(*change).act != Act::Save;
            let members = view.iter().filter(is_about_members).collect();
            self.storage = self.storage.or(self.history.with_past(members));
            return;
        }
        if brain.clean_keys().and(keys).is_empty() {
            let key = self.new_key();
            self.sign_as(computer, signer, Act::NewKey { key, proof: true });
            self.computers[computer].keys = keys.with(key);
        }
        self.hand_over(computer);
        self.storage = self.storage.or(self.computers[computer].view);
    }

    fn new_key(&mut self) -> Key {
        self.next_key += 1;
        self.next_key - 1
    }

    /// "A device that belongs gives all such keys that it has to everybody who belongs, and to
    /// nobody else. It can only do that when it has the announcement."
    fn hand_over(&mut self, computer: usize) {
        let Computer { view, keys, .. } = self.computers[computer];
        let brain = self.brain(computer);
        let to = brain.members();
        let keys: Set = keys.iter().filter(|key| brain.is_key(*key)).collect();
        for signer in to.iter() {
            let all = self.keys_for(signer).or(keys);
            self.keys_for.insert(signer, all);
        }
        for key in keys.iter() {
            let is_known = |old: &HandOver| {
                old.key == key && old.view.is_part_of(view) && to.is_part_of(old.to)
            };
            if !self.hand_overs.iter().any(is_known) {
                self.hand_overs.push(HandOver { view, key, to });
            }
        }
    }

    /// From now on, everybody is online, and nothing is held back any more. Tells how often all of
    /// them had to exchange until nobody had anything new to say.
    pub fn everything_arrives(&mut self, all_at_once: bool) -> usize {
        self.storage = self.history.all();
        for round in 1..20 {
            let (count, start) = (self.history.len(), self.storage);
            for computer in 0..self.computers.len() {
                let arrives = if all_at_once { start } else { self.storage };
                self.sync(computer, arrives);
            }
            if self.history.len() == count {
                return round;
            }
        }
        panic!("the computers make new keys for ever");
    }
}

/// What thieves do.
impl World {
    /// Somebody else has the key of this computer or kit now.
    pub fn steal(&mut self, signer: Signer) {
        self.stolen = self.stolen.with(signer);
        self.thieves = self.thieves.with(signer);
    }

    /// A thief signs something and claims to have seen exactly these changes.
    pub fn sign_as_a_thief(&mut self, by: Signer, past: Set, act: Act) -> usize {
        let change = self.history.as_the_program_signs(by, past, act);
        let place = self.history.push(change);
        self.evil = self.evil.with(place);
        place
    }

    /// Something that a thief signed, with an invented past.
    pub fn evil_change(&mut self, dice: &mut Dice) -> Option<usize> {
        let by = dice.one_of(self.thieves)?;
        let past = self.any_past(by, dice);
        let history = &self.history;
        let real = history.taken_in(history.all());
        let log = history.log(by).and(past);
        let prev = match dice.chance(70) {
            true => history.log_ends(log),
            false => dice.some_of(log),
        };
        let mut change = Change {
            by,
            number: history.next_number(prev),
            prev,
            seen: history.ends(past).without(history.log(by)),
            act: Act::Save,
            at: dice.below(2 * history.len() + 1) as i64,
            broken: false,
        };
        change.act = self.evil_act(real, dice);
        if dice.chance(5) {
            self.spoil(&mut change, dice);
        }
        let place = self.history.push(change);
        self.evil = self.evil.with(place);
        Some(place)
    }

    /// Anything that this signer can claim to have seen. It always knows who has brought it in.
    fn any_past(&self, by: Signer, dice: &mut Dice) -> Set {
        let history = &self.history;
        let real = history.taken_in(history.all());
        let grounds = real.iter().filter(|c| history.brings_in(*c, by));
        let ground = dice.one_of(grounds.collect()).into_iter().collect();
        history.with_past(dice.some_of(real).or(ground))
    }

    fn evil_act(&mut self, real: Set, dice: &mut Dice) -> Act {
        let signers = self.history.signers();
        let kits: Set = signers.filter(|s| self.history.is_kit(*s)).collect();
        let devices = Set::below(self.history.signers().len()).without(kits);
        let somebody = |dice: &mut Dice, set| dice.one_of(set).unwrap_or(FIRST_DEVICE);
        match dice.below(100) {
            0..45 => {
                // "A kit in the place of a device means nobody, and so does a device in the place
                // of a kit."
                let whom = if dice.chance(97) { devices } else { kits };
                let who = somebody(dice, whom);
                let last = self.any_last(who, real, dice);
                Act::Remove { who, last }
            }
            45..65 => {
                let mut named = dice.some_of(kits);
                if dice.chance(5) {
                    named = named.with(somebody(dice, devices));
                }
                let old = named
                    .iter()
                    .map(|who| (who, self.any_last(who, real, dice)));
                let old = old.collect();
                let kit = match self.has_room() && dice.chance(80) {
                    true => self.new_paper(),
                    // The proof of a kit is no secret, so anybody can bring it in once more.
                    false => somebody(dice, kits),
                };
                if !kits.contains(kit) {
                    self.thieves = self.thieves.with(kit);
                }
                Act::NewKit { kit, old }
            }
            65..85 => {
                let who = match self.has_room() && dice.chance(75) {
                    true => self.new_device(),
                    false => somebody(dice, devices),
                };
                if !devices.contains(who) {
                    self.thieves = self.thieves.with(who);
                }
                Act::Add(who)
            }
            85..95 => self.evil_key(dice),
            95..97 => Act::Unknown,
            _ => Act::Save,
        }
    }

    fn any_last(&self, who: Signer, real: Set, dice: &mut Dice) -> Set {
        let log = self.history.log(who).and(real);
        match dice.below(4) {
            0 => Set::EMPTY,
            1 => dice.some_of(log),
            _ => {
                let first_bad = dice.one_of(log).into_iter().collect();
                self.history.last_before(log, first_bad)
            }
        }
    }

    /// "The id of a key is no secret [...] So the proof is something that only somebody with the
    /// key can make."
    fn evil_key(&mut self, dice: &mut Dice) -> Act {
        if dice.chance(50) {
            let key = self.new_key();
            for thief in self.thieves.iter() {
                let all = self.keys_for(thief).with(key);
                self.keys_for.insert(thief, all);
            }
            return Act::NewKey { key, proof: true };
        }
        let key = dice.below(self.next_key);
        let has_it = |thief| self.keys_for(thief).contains(key);
        let proof = self.thieves.iter().any(has_it);
        Act::NewKey { key, proof }
    }

    /// Make it a change that rule 3 throws away.
    fn spoil(&self, change: &mut Change, dice: &mut Dice) {
        let own = self.history.log(change.by);
        let others = self.history.all().without(own);
        match dice.below(5) {
            0 => change.broken = true,
            1 => change.number += 1,
            2 => change.prev = change.prev.or(dice.some_of(others)),
            3 => change.seen = change.seen.or(dice.some_of(own)),
            _ => {
                if let Act::Remove { last, .. } = &mut change.act {
                    *last = last.or(dice.some_of(self.history.all()));
                }
            }
        }
    }
}

/// What happens by chance.
impl World {
    pub fn random(dice: &mut Dice, plan: &Plan) -> Self {
        let mut world = Self::new();
        for _ in 0..1 + dice.below(4 + plan.thefts) {
            let computer = dice.below(world.computers.len());
            world.pair(computer);
            if dice.chance(70) {
                let computer = dice.below(world.computers.len());
                world.sync(computer, world.storage);
            }
        }
        for _ in 0..1 + dice.below(plan.steps) {
            if !world.thieves.is_empty() && dice.chance(40) {
                world.a_thief_does_something(dice);
            } else {
                world.the_person_does_something(dice, plan);
            }
        }
        world
    }

    /// A brain in which nobody is honest. First, everybody adds somebody who adds somebody else, in
    /// long rows and often in several ways, and many announce a vault key. Then they quarrel.
    pub fn quarrel(dice: &mut Dice) -> Self {
        let mut world = Self::new();
        world.steal(FIRST_DEVICE);
        world.steal(FIRST_KIT);
        let mut devices = vec![FIRST_DEVICE];
        for _ in 0..8 + dice.below(16) {
            // Mostly one of the last ones, because that makes the rows long.
            let by = devices[devices.len() - 1 - dice.below(devices.len().min(3))];
            let act = match dice.below(10) {
                0..3 => world.evil_key(dice),
                3..7 if world.has_room() => {
                    let new = world.new_device();
                    world.thieves = world.thieves.with(new);
                    devices.push(new);
                    Act::Add(new)
                }
                _ => Act::Add(devices[dice.below(devices.len())]),
            };
            let past = world.any_past(by, dice);
            world.sign_as_a_thief(by, past, act);
        }
        for _ in 0..5 + dice.below(15) {
            world.evil_change(dice);
        }
        world
    }

    pub fn a_thief_does_something(&mut self, dice: &mut Dice) {
        let Some(change) = self.evil_change(dice) else {
            return;
        };
        let shown = self.history.with_past(Set::one(change));
        match dice.below(4) {
            // Everybody can see it.
            0 | 1 => self.storage = self.storage.or(shown),
            // Only one computer gets it, and the thief makes sure that it gets nothing else.
            2 => {
                let computer = dice.below(self.computers.len());
                self.sync(computer, shown);
            }
            // The thief keeps it for later.
            _ => {}
        }
    }

    pub fn the_person_does_something(&mut self, dice: &mut Dice, plan: &Plan) {
        let computer = dice.below(self.computers.len());
        let signer = self.computers[computer].signer;
        match dice.below(100) {
            0..35 => {
                // Some files can be on their way still, or somebody holds them back.
                let arrives = match dice.chance(85) {
                    true => self.storage,
                    false => dice.some_of(self.storage),
                };
                self.sync(computer, arrives);
            }
            35..45 => {
                self.sign(computer, Act::Save);
            }
            45..53 if self.has_room() => {
                self.pair(computer);
            }
            53..73 if plan.removals => {
                let Some((who, last)) = self.whom_to_remove(computer, signer, plan, dice) else {
                    return;
                };
                self.sign(computer, Act::Remove { who, last });
            }
            73..79 if plan.new_kits && self.has_room() => {
                let last = match dice.chance(70) {
                    true => Last::BeforeTheTheft,
                    false => Last::WithoutChoice,
                };
                if plan.kits_wait_for_news {
                    self.sync(computer, self.history.all());
                }
                let mut old = self.history.all_kits(self.computers[computer].view);
                for (kit, end) in &mut old {
                    *end = self.last(computer, *kit, signer, last, dice);
                }
                self.new_kit(computer, old);
                if plan.kits_wait_for_news {
                    self.storage = self.history.all();
                }
            }
            79..87 if plan.removals => {
                let kit = dice.one_of(self.papers).unwrap_or(FIRST_KIT);
                let Some((who, last)) = self.whom_to_remove(computer, kit, plan, dice) else {
                    return;
                };
                self.sign_with_kit(computer, kit, Act::Remove { who, last });
            }
            87..92 if self.has_room() => {
                let kit = dice.one_of(self.papers).unwrap_or(FIRST_KIT);
                let brain = Brain::of(&self.history, self.storage);
                let (mut lost, members) = (Set::EMPTY, brain.members());
                for who in members.iter().filter(|who| !self.history.is_kit(*who)) {
                    let is_lost = match self.thieves.contains(who) {
                        true => plan.removals && dice.chance(90),
                        false => plan.honest_are_removed && dice.chance(20),
                    };
                    lost = if is_lost { lost.with(who) } else { lost };
                }
                self.recover(kit, self.storage, lost);
            }
            92..95 => {
                // Its files were copied, or a backup came back, and both go on.
                self.computers.push(self.computers[computer]);
            }
            95..100 => self.somebody_steals(dice, plan),
            _ => {}
        }
    }

    /// Most of the time, the person removes a thief and knows since when.
    fn whom_to_remove(
        &self,
        computer: usize,
        by: Signer,
        plan: &Plan,
        dice: &mut Dice,
    ) -> Option<(Signer, Set)> {
        let brain = self.brain(computer);
        let known = self.history.signers().filter(|s| brain.knows(*s));
        let known: Set = known.filter(|s| !self.history.is_kit(*s)).collect();
        let thieves = known.and(self.thieves);
        let (who, last) = if plan.honest_are_removed && dice.chance(25) {
            let last = [Last::WithoutChoice, Last::Any][usize::from(dice.chance(25))];
            (dice.one_of(known.without(thieves))?, last)
        } else {
            let last = match dice.below(10) {
                0..7 => Last::BeforeTheTheft,
                7..9 => Last::WithoutChoice,
                _ => Last::Any,
            };
            (dice.one_of(thieves)?, last)
        };
        Some((who, self.last(computer, who, by, last, dice)))
    }

    fn somebody_steals(&mut self, dice: &mut Dice, plan: &Plan) {
        let stolen = self.stolen.iter().filter(|s| !self.history.is_kit(*s));
        if stolen.count() < plan.thefts && self.computers.len() > 1 {
            let computer = dice.below(self.computers.len());
            self.steal(self.computers[computer].signer);
            // Most thieves take the computer away. Others only copy its key.
            if dice.chance(85) {
                self.computers.remove(computer);
            }
        }
        if plan.kits_are_stolen && dice.chance(30) {
            let kit = dice.one_of(self.papers).unwrap_or(FIRST_KIT);
            self.steal(kit);
        }
    }
}

impl fmt::Display for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let thieves = self.thieves.iter().map(|s| self.history.signer_name(s));
        let evil = self.evil.iter().map(|c| self.history.name(c));
        let (thieves, evil): (Vec<_>, Vec<_>) = (thieves.collect(), evil.collect());
        writeln!(f, "In the hands of a thief: {}", thieves.join(" "))?;
        writeln!(f, "Signed by a thief: {}", evil.join(" "))?;
        write!(f, "{}", self.history)
    }
}
