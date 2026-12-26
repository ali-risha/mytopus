//! What an honest computer signs: "What the program does" in `docs/design.md`.

use super::reference::{Act, Change, History, Signer};
use super::set::Set;

impl History {
    /// Those that no other one of them has seen.
    pub fn ends(&self, changes: Set) -> Set {
        let seen = changes.iter().map(|change| self.past(change));
        changes.without(seen.fold(Set::EMPTY, Set::or))
    }

    /// The ends of a log, one for each branch.
    pub fn log_ends(&self, log: Set) -> Set {
        let before = log.iter().map(|change| self.change(change).prev);
        log.without(self.with_all_before(before.fold(Set::EMPTY, Set::or)))
    }

    /// "A new change names in `prev` all ends of its author's log, so it ties branches together. In
    /// `seen` it names all other changes that nothing else it knows has seen. So it has seen
    /// everything that is on this computer."
    pub fn as_the_program_signs(&self, by: Signer, on_this_computer: Set, act: Act) -> Change {
        let own = self.log(by);
        let prev = self.log_ends(own.and(on_this_computer));
        Change {
            by,
            number: self.next_number(prev),
            prev,
            seen: self.ends(on_this_computer).without(own),
            act,
            at: self.len() as i64,
            broken: false,
        }
    }

    pub fn next_number(&self, prev: Set) -> u64 {
        let highest = prev.iter().map(|change| self.change(change).number).max();
        highest.unwrap_or(0) + 1
    }

    /// "Without another choice of the person, `last` is everything that has arrived from the
    /// removed device. If that device had itself shut out the one who signs now, then `last` ends
    /// before that."
    pub fn last_without_choice(&self, on_this_computer: Set, who: Signer, by: Signer) -> Set {
        let log = on_this_computer.and(self.log(who));
        let shuts_me_out = |change: usize| self.is_cut(change) && self.names_signer(change, by);
        self.last_before(log, log.iter().filter(|c| shuts_me_out(*c)).collect())
    }

    /// The ends of a log if these changes and all after them are taken away.
    pub fn last_before(&self, log: Set, first_bad: Set) -> Set {
        let is_good = |change: &usize| {
            let start = self.with_all_before(Set::one(*change));
            start.and(first_bad).is_empty()
        };
        self.log_ends(log.iter().filter(is_good).collect())
    }

    /// "A new kit names in `old` all kits that are known, also those that are out already."
    pub fn all_kits(&self, on_this_computer: Set) -> Vec<(Signer, Set)> {
        let is_known = |kit: &Signer| {
            let brings_it_in = |change| self.brings_in(change, *kit);
            *kit == super::reference::FIRST_KIT || on_this_computer.iter().any(brings_it_in)
        };
        self.signers()
            .filter(|signer| self.is_kit(*signer))
            .filter(is_known)
            .map(|kit| (kit, self.log_ends(on_this_computer.and(self.log(kit)))))
            .collect()
    }

    /// These changes and everything that they have seen, which is what a computer can know.
    pub fn with_past(&self, changes: Set) -> Set {
        changes.iter().fold(changes, |all, c| all.or(self.past(c)))
    }
}
