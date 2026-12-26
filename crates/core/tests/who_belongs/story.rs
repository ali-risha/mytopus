//! Histories that are told by hand, step by step.

use std::collections::BTreeMap;

use super::compare::same_result;
use super::real::Real;
use super::reference::{Act, Brain, FIRST_KEY, History, Key, Signer};
use super::set::Set;

/// Somebody does something on their computer, and has only seen what this computer knows. Nobody
/// hears of anything by themselves.
#[derive(Clone)]
pub struct Story {
    pub history: History,
    signers: BTreeMap<String, Signer>,
    /// What each computer knows.
    knows: BTreeMap<String, Set>,
    /// Everything from before the quarrel.
    peace: Set,
    keys: Key,
}

impl Story {
    /// "A, H and X are devices, and K0 is the first kit. A and K0 are from the genesis record, and
    /// A has added H and X."
    pub fn new() -> Self {
        Self::with(&["H", "X"])
    }

    /// The same with other computers than H and X. All of them know everything so far.
    pub fn with(others: &[&str]) -> Self {
        let history = History::new("A", "K0");
        let signers = history.signers();
        let signers = signers.map(|s| (history.signer_name(s).to_owned(), s));
        let mut story = Self {
            signers: signers.collect(),
            knows: BTreeMap::from([("A".to_owned(), Set::EMPTY)]),
            peace: Set::EMPTY,
            keys: FIRST_KEY,
            history,
        };
        for other in others {
            story.adds("A", other);
        }
        story.peace = story.history.all();
        for known in story.knows.values_mut() {
            *known = story.peace;
        }
        story
    }

    pub fn signer(&self, name: &str) -> Signer {
        *self.signers.get(name).expect("somebody in this story")
    }

    /// Something that somebody signs on a computer: with its own key, or with a kit.
    pub fn signs(&mut self, by: &str, on: &str, act: Act) -> usize {
        let by = self.signer(by);
        let change = self.history.as_the_program_signs(by, self.knows[on], act);
        let place = self.history.push(change);
        assert!(!self.history.is_refused(place), "everybody takes it in");
        let known = self.knows[on].with(place);
        self.knows.insert(on.to_owned(), known);
        place
    }

    /// The new computer knows everything that the old one knows.
    pub fn adds(&mut self, who: &str, new: &str) -> usize {
        self.adds_with(who, who, new)
    }

    /// Add a computer with a kit.
    pub fn adds_with(&mut self, kit: &str, on: &str, new: &str) -> usize {
        let signer = self.history.device(new);
        self.signers.insert(new.to_owned(), signer);
        let place = self.signs(kit, on, Act::Add(signer));
        self.knows.insert(new.to_owned(), self.knows[on]);
        place
    }

    /// Add a computer that somebody else has added before. Its key is known from that change.
    pub fn adds_again(&mut self, who: &str, other: &str) -> usize {
        self.signs(who, who, Act::Add(self.signer(other)))
    }

    /// Contents, or that some are deleted or approved.
    pub fn saves(&mut self, who: &str) -> usize {
        self.signs(who, who, Act::Save)
    }

    /// Somebody has a new computer that does not belong to the brain so far. It knows what is in
    /// the storage, but not what happened since the start of the story.
    pub fn buys(&mut self, new: &str) {
        self.knows.insert(new.to_owned(), self.peace);
    }

    /// "Whoever removes somebody here gives the changes from before the quarrel as the last ones
    /// that count."
    pub fn removes(&mut self, who: &str, other: &str) -> usize {
        self.removes_with(who, who, other)
    }

    /// Remove a computer with a kit.
    pub fn removes_with(&mut self, kit: &str, on: &str, other: &str) -> usize {
        let log = self.history.log(self.signer(other));
        let last = self.history.log_ends(self.peace.and(log));
        self.removes_until(kit, on, other, last)
    }

    /// Remove a computer, but give these changes as the last ones that count.
    pub fn removes_until(&mut self, by: &str, on: &str, other: &str, last: Set) -> usize {
        let who = self.signer(other);
        self.signs(by, on, Act::Remove { who, last })
    }

    /// What the program takes as the last changes that count, if the person does not choose.
    pub fn without_choice(&self, by: &str, on: &str, other: &str) -> Set {
        // A computer that was only bought so far is no signer.
        let keep = [by, on]
            .into_iter()
            .filter_map(|name| self.signers.get(name));
        let keep: Vec<Signer> = keep.copied().collect();
        self.history
            .last_without_choice(self.knows[on], self.signer(other), &keep)
    }

    /// Make a kit in place of all that the computer knows, as the program does.
    pub fn makes_kit(&mut self, who: &str, kit: &str) -> usize {
        let old = self.history.all_kits(self.knows[who]);
        self.makes_kit_in_place_of(who, kit, old)
    }

    /// Make a kit in place of these ones, each with the last changes of it that count.
    pub fn makes_kit_in_place_of(
        &mut self,
        who: &str,
        kit: &str,
        old: Vec<(Signer, Set)>,
    ) -> usize {
        let new = self.history.kit(kit);
        self.signers.insert(kit.to_owned(), new);
        self.signs(who, who, Act::NewKit { kit: new, old })
    }

    pub fn makes_key(&mut self, who: &str) -> Key {
        self.keys += 1;
        let key = self.keys;
        self.signs(who, who, Act::NewKey { key, proof: true });
        key
    }

    /// Somebody hears of everything that happened.
    pub fn hears_everything(&mut self, who: &str) {
        self.knows.insert(who.to_owned(), self.history.all());
    }

    /// What follows once everybody has heard of everything.
    pub fn brain(&self) -> Brain<'_> {
        Brain::of(&self.history, self.history.all())
    }

    /// What follows from everything that this computer knows.
    pub fn brain_of(&self, computer: &str) -> Brain<'_> {
        Brain::of(&self.history, self.knows[computer])
    }

    /// Who belongs once everybody has heard of everything, and who is out but contested.
    #[track_caller]
    pub fn check(&self, belong: &str, contested: &str) {
        self.check_brain(self.brain(), belong, contested);
    }

    /// The same for what this computer knows.
    #[track_caller]
    pub fn check_for(&self, computer: &str, belong: &str, contested: &str) {
        self.check_brain(self.brain_of(computer), belong, contested);
    }

    #[track_caller]
    fn check_brain(&self, brain: Brain, belong: &str, contested: &str) {
        let names = |signers: Set| {
            let names = signers.iter().map(|s| self.history.signer_name(s));
            let mut names: Vec<_> = names.collect();
            names.sort_unstable();
            names.join(" ")
        };
        let result = (names(brain.members()), names(brain.contested()));
        let expected = (belong.to_owned(), contested.to_owned());
        assert_eq!(result, expected, "\n{}", self.history);
        let real = Real::new(&self.history, false);
        same_result(&real, brain.here()).expect("the real code says the same");
    }
}
