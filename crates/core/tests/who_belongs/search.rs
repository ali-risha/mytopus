//! All short histories: everything that a few people with a few computers can do in a few steps.
//!
//! Whoever acts can have heard of any part of what happened before. So this also covers every order
//! in which news can travel, everything that is held back, and every storage that is out of date.
//! Only one thing is left out: if a recovery removes several computers, it does so in one order.

use super::histories::{Computer, World};
use super::reference::{Act, Brain, Change, FIRST_KEY, FIRST_KIT, History, Signer};
use super::set::Set;

/// What honest people have heard of when they sign something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// Anything between nothing at all and everything.
    Slow,
    /// Everything that was ever signed.
    Fast,
}

/// Who is there at the start, and what may happen then.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// How many times somebody does something.
    pub steps: usize,
    /// How many computers there are at the start. A has added the others.
    pub computers: usize,
    /// The files of A were copied, so A exists twice.
    pub a_copy: bool,
    /// The last one of the computers is stolen. The thief signs whatever they like with it.
    pub a_thief: bool,
    /// The thief has a copy of the paper with the kit K0, too.
    pub a_stolen_kit: bool,
    /// The person removes nobody but thieves, and knows exactly what these did. Otherwise, the
    /// person also adds, loses and removes honest computers, uses kits to restore the brain, and
    /// lets the program choose which changes are the last ones that count.
    pub no_mistakes: bool,
    pub news: News,
    /// Somebody can announce a new vault key, once.
    pub a_new_key: bool,
}

/// Three computers, and a thief who has the last one.
pub const A_THEFT: Setting = Setting {
    steps: 3,
    computers: 3,
    a_copy: false,
    a_thief: true,
    a_stolen_kit: false,
    no_mistakes: true,
    news: News::Slow,
    a_new_key: false,
};

/// Look at every history of this kind, and tell how many there are.
pub fn all_histories(setting: Setting, look: &mut dyn FnMut(&World)) -> usize {
    let mut world = World::new();
    for _ in 1..setting.computers {
        world.pair(0).expect("A belongs");
    }
    for computer in &mut world.computers {
        computer.view = world.history.all();
    }
    if setting.a_thief {
        let stolen = world.computers.pop().expect("there is at least one");
        world.steal(stolen.signer);
    }
    if setting.a_stolen_kit {
        world.steal(FIRST_KIT);
    }
    if setting.a_copy {
        world.computers.push(world.computers[0]);
    }
    let mut search = Search {
        setting,
        peace: world.history.all(),
        starts: Vec::new(),
        look,
        count: 0,
    };
    search.go_on(&world);
    search.count
}

/// Every part of a history that has seen nothing outside of it, so everything that one computer can
/// know at some moment. This much is in all of them.
pub fn parts(history: &History, at_least: Set) -> impl Iterator<Item = Set> {
    let others = history.all().without(at_least);
    subsets(others)
        .map(move |some| at_least.or(some))
        .filter(|part| history.with_past(*part) == *part)
}

fn subsets(set: Set) -> impl Iterator<Item = Set> {
    let members: Vec<usize> = set.iter().collect();
    (0..1_u32 << members.len()).map(move |choice| {
        let all = members.iter().enumerate();
        let chosen = all.filter(|(place, _)| choice >> place & 1 == 1);
        chosen.map(|(_, member)| *member).collect()
    })
}

/// Something that somebody can do: sign one change, or a few in a row.
type Step = Box<dyn FnOnce(&mut World)>;

struct Search<'a> {
    setting: Setting,
    /// Everything from before the first step. Everybody has heard of that.
    peace: Set,
    /// The place of the first change of each step so far.
    starts: Vec<usize>,
    look: &'a mut dyn FnMut(&World),
    count: usize,
}

impl Search<'_> {
    fn go_on(&mut self, world: &World) {
        self.count += 1;
        (self.look)(world);
        if self.starts.len() == self.setting.steps {
            return;
        }
        for step in self.possible_steps(world) {
            let mut next = world.clone();
            step(&mut next);
            let start = world.history.len();
            if self.is_the_first_order(&next.history, start) {
                self.starts.push(start);
                self.go_on(&next);
                self.starts.pop();
            }
        }
    }

    /// If two steps don't need each other, then it makes no difference which of them comes first.
    /// Look at only one of the two orders: the one that is sorted.
    fn is_the_first_order(&self, history: &History, new: usize) -> bool {
        // A step needs what it has seen. And nobody can name a signer before there is one.
        let named = history.signers().filter(|s| history.names_signer(new, *s));
        let first = |s| (0..new).find(|change| history.brings_in(*change, s));
        let needed = history.past(new).or(named.filter_map(first).collect());
        let could_start = needed.iter().last().map_or(0, |last| last + 1);
        let mut before = self.starts.iter().filter(|start| **start >= could_start);
        before.all(|start| sort_key(history, *start) <= sort_key(history, new))
    }

    fn possible_steps(&self, world: &World) -> Vec<Step> {
        let mut steps = Vec::new();
        for (computer, Computer { view, .. }) in world.computers.iter().enumerate() {
            for view in self.views(world, *view) {
                self.person_can_sign(world, computer, view, &mut steps);
            }
        }
        if !self.setting.no_mistakes {
            for storage in self.views(world, Set::EMPTY) {
                person_can_recover(world, storage, &mut steps);
            }
        }
        for by in world.thieves.iter() {
            for past in parts(&world.history, self.peace) {
                if Brain::of(&world.history, past).knows(by) {
                    self.thief_can_sign(world, by, past, &mut steps);
                }
            }
        }
        steps
    }

    /// What an honest computer can have heard of by now, if it knew this much before.
    fn views(&self, world: &World, before: Set) -> Vec<Set> {
        match self.setting.news {
            News::Slow => parts(&world.history, self.peace.or(before)).collect(),
            News::Fast => vec![world.history.all()],
        }
    }

    fn person_can_sign(&self, world: &World, computer: usize, view: Set, steps: &mut Vec<Step>) {
        let history = &world.history;
        let brain = Brain::of(history, view);
        let me = world.computers[computer].signer;
        let i_belong = brain.belongs(me);
        let mut sign = |by, act| {
            steps.push(Box::new(move |world: &mut World| {
                world.computers[computer].view = view;
                world.sign_as(computer, by, act);
            }));
        };
        // If somebody uses a kit on a computer that is out, then this computer is in again, or the
        // program refuses to sign. Those who make mistakes only do it on one that belongs.
        let has_kits = i_belong || self.setting.no_mistakes;
        let kits = world.papers.iter().filter(|_| has_kits);
        let kits = kits.filter(|kit| brain.belongs(*kit));
        for by in kits.chain(i_belong.then_some(me)) {
            for who in devices(&brain, history).without(Set::one(me)).iter() {
                for last in self.ends_for_person(world, view, who, &[by, me]) {
                    sign(by, Act::Remove { who, last });
                }
            }
        }
        if !i_belong {
            return;
        }
        if let Some(act) = self.new_key(history) {
            sign(me, act);
        }
        let everything = history.all_kits(view);
        let before_the_theft = everything.iter().map(|(kit, _)| {
            let log = view.and(history.log(*kit));
            (*kit, history.last_before(log, world.evil))
        });
        let mut choices = vec![before_the_theft.collect(), everything];
        choices.dedup();
        for old in choices {
            steps.push(Box::new(move |world| {
                world.computers[computer].view = view;
                world.new_kit(computer, old);
            }));
        }
        if !self.setting.no_mistakes {
            steps.push(Box::new(move |world| {
                world.computers[computer].view = view;
                world.pair(computer);
            }));
        }
    }

    /// Which changes of somebody the person can choose as the last ones that count. The program does
    /// not let anything count that is against those to `keep`.
    fn ends_for_person(&self, world: &World, view: Set, who: Signer, keep: &[Signer]) -> Vec<Set> {
        let history = &world.history;
        let mut ends = Vec::new();
        if world.thieves.contains(who) {
            ends.push(history.last_before(view.and(history.log(who)), world.evil));
        }
        if !self.setting.no_mistakes {
            ends.push(history.last_without_choice(view, who, keep));
        }
        ends.dedup();
        ends
    }

    fn new_key(&self, history: &History) -> Option<Act> {
        let is_one = |change: usize| matches!(history.change(change).act, Act::NewKey { .. });
        let may_be = self.setting.a_new_key && !history.all().iter().any(is_one);
        may_be.then_some(Act::NewKey {
            key: FIRST_KEY + 1,
            proof: true,
        })
    }

    fn thief_can_sign(&self, world: &World, by: Signer, past: Set, steps: &mut Vec<Step>) {
        let history = &world.history;
        let mut sign = |act| {
            steps.push(Box::new(move |world: &mut World| {
                world.sign_as_a_thief(by, past, act);
            }));
        };
        // It is no use to shut out other thieves. But a thief can replace the stolen kit.
        let honest = history.signers().filter(|s| !world.thieves.contains(*s));
        let honest: Set = honest.chain([FIRST_KIT]).collect();
        for who in honest.iter().filter(|who| !history.is_kit(*who)) {
            for last in self.ends_for_thief(history, who) {
                sign(Act::Remove { who, last });
            }
        }
        // It does nothing if a kit announces one.
        if let Some(act) = self.new_key(history).filter(|_| !history.is_kit(by)) {
            sign(act);
        }
        // At most one friend and one kit, because there would be too many histories otherwise.
        let friends = world.thieves.without(world.stolen);
        if !friends.iter().any(|friend| !history.is_kit(friend)) {
            steps.push(Box::new(move |world| {
                let friend = world.new_device();
                world.thieves = world.thieves.with(friend);
                world.sign_as_a_thief(by, past, Act::Add(friend));
            }));
        }
        if friends.iter().any(|friend| history.is_kit(friend)) {
            return;
        }
        let mut choices = vec![Vec::new()];
        for kit in honest.iter().filter(|who| history.is_kit(*who)) {
            let without = choices.clone();
            for last in self.ends_for_thief(history, kit) {
                choices.extend(
                    without
                        .iter()
                        .map(|old| [&old[..], &[(kit, last)]].concat()),
                );
            }
        }
        for old in choices {
            steps.push(Box::new(move |world| {
                let kit = world.new_paper();
                world.thieves = world.thieves.with(kit);
                world.sign_as_a_thief(by, past, Act::NewKit { kit, old });
            }));
        }
    }

    /// Which changes of somebody a thief can choose as the last ones that count: none at all, or
    /// everything from before the first step and any part of the rest.
    fn ends_for_thief(&self, history: &History, who: Signer) -> Vec<Set> {
        let log = history.log(who);
        let before = log.and(self.peace);
        let some = subsets(log.without(before)).map(|some| history.log_ends(before.or(some)));
        let mut ends: Vec<Set> = some.chain([Set::EMPTY]).collect();
        ends.sort_unstable();
        ends.dedup();
        ends
    }
}

/// All devices that anybody ever added.
fn devices(brain: &Brain, history: &History) -> Set {
    let known = history.signers().filter(|s| brain.knows(*s));
    known.filter(|s| !history.is_kit(*s)).collect()
}

/// Restore the brain with any kit, after any computers were lost.
fn person_can_recover(world: &World, storage: Set, steps: &mut Vec<Step>) {
    let brain = Brain::of(&world.history, storage);
    let devices = devices(&brain, &world.history).and(brain.members());
    for kit in world.papers.iter().filter(|kit| brain.belongs(*kit)) {
        for lost in subsets(devices) {
            steps.push(Box::new(move |world| {
                world.recover(kit, storage, lost);
            }));
        }
    }
}

/// Something about a change that does not depend on its place in the history.
fn sort_key(history: &History, change: usize) -> (Signer, usize, usize) {
    let Change { by, act, .. } = history.change(change);
    let (kind, object) = match act {
        Act::Add(who) => (1, *who),
        Act::Remove { who, .. } => (2, *who),
        Act::NewKit { kit, .. } => (3, *kit),
        Act::NewKey { key, .. } => (4, *key),
        Act::Save | Act::Unknown => (5, 0),
    };
    (*by, kind, object)
}
