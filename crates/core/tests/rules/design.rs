//! The examples from the design, in the same order.

use mytopus_core::membership::Membership;

use crate::history::{A, History, K0, Random, Set, What, one};
use crate::slow::Slow;

/// A brain with the devices A, H and X and the kit K0. A has added H and X.
struct Example {
    history: History,
    names: Vec<&'static str>,
    /// Everything from before the quarrel.
    before: Set,
}

const H: usize = 2;
const X: usize = 3;

impl Example {
    fn new() -> Self {
        let mut example = Self {
            history: History::new(),
            names: vec!["A", "K0"],
            before: 0,
        };
        for name in ["H", "X"] {
            let new = example.somebody(name, false);
            example.act(A, What::Add(new));
        }
        example.before = example.history.all();
        example
    }

    fn somebody(&mut self, name: &'static str, is_kit: bool) -> usize {
        self.names.push(name);
        self.history.signer(is_kit)
    }

    /// After having seen everything.
    fn act(&mut self, who: usize, what: What) -> usize {
        self.act_with(who, self.history.all(), what)
    }

    /// Without having seen anything of the quarrel.
    fn act_blindly(&mut self, who: usize, what: What) -> usize {
        self.act_with(who, self.before, what)
    }

    fn act_with(&mut self, who: usize, known: Set, what: What) -> usize {
        let at = i64::try_from(self.history.changes.len()).unwrap();
        self.history.act(who, known, at, what)
    }

    /// Remove somebody, but what they did before the quarrel stays.
    fn removal(&self, whom: usize) -> What {
        What::Remove(whom, self.history.ends(whom, self.before))
    }

    /// Make a new kit in place of others. What those did before the quarrel stays.
    fn new_kit(&mut self, name: &'static str, old: &[usize]) -> What {
        let old = old
            .iter()
            .map(|kit| (*kit, self.history.ends(*kit, self.before)));
        let old = old.collect();
        What::NewKit(self.somebody(name, true), old)
    }

    fn membership(&self) -> Membership {
        let real = self.history.compute(self.history.all(), &mut Random(1));
        Slow::new(&self.history, self.history.all()).compare(&real);
        real
    }

    #[track_caller]
    fn expect(&self, belong: &str, contested: &str) {
        let real = self.membership();
        let named = |is_one: &dyn Fn(usize) -> bool| {
            let mut names: Vec<&str> = self.names.clone();
            let mut number = 0..;
            names.retain(|_| is_one(number.next().unwrap()));
            names.sort_unstable();
            names.join(" ")
        };
        let id = |number: usize| &self.history.signers[number].id;
        assert_eq!(named(&|number| real.belongs(id(number))), belong);
        assert_eq!(named(&|number| real.is_contested(id(number))), contested);
    }
}

#[test]
fn a_removal_that_somebody_had_not_heard_of() {
    let mut example = Example::new();
    example.act(A, example.removal(X));
    example.act_blindly(H, example.removal(A));
    example.expect("H K0", "X");
    example.act(H, example.removal(A));
    example.expect("H K0 X", "");
}

/// H has added F, and F has added G. X shuts out H, and so the others, but is out itself. Nobody may
/// be out without a reason, or the person would see somebody who seems to belong and gets nothing.
#[test]
fn whoever_is_out_has_a_reason_over_several_steps() {
    let mut example = Example::new();
    let f = example.somebody("F", false);
    example.act(H, What::Add(f));
    let g = example.somebody("G", false);
    example.act(f, What::Add(g));
    example.act(A, example.removal(X));
    let cut = example.act_blindly(X, What::Remove(H, 0));
    example.expect("A K0", "F G H");
    let real = example.membership();
    let id = |number: usize| &example.history.signers[number].id;
    for who in [H, f, g] {
        let [reason] = &real.members[id(who)].out[..] else {
            panic!("there is one reason");
        };
        assert_eq!(&reason.who, id(H));
        assert_eq!(reason.by.by, *id(X));
        let change = &example.history.changes[cut].entry.id;
        assert_eq!(reason.by.change.as_ref(), Some(change));
        assert!(!reason.by.counts && reason.by_is_out);
    }
}

#[test]
fn a_removal_with_a_kit_takes_back_what_it_hits() {
    let mut example = Example::new();
    example.act(A, example.removal(X));
    example.act_blindly(K0, example.removal(A));
    example.expect("H K0 X", "");
}

#[test]
fn a_quarrel_about_the_kit() {
    let mut example = Example::new();
    example.act(A, example.removal(X));
    let k1 = example.new_kit("K1", &[K0]);
    example.act(A, k1);
    example.act_blindly(X, example.removal(A));
    example.expect("H", "A K0 K1 X");
    let k2 = example.new_kit("K2", &[K0, 4]);
    example.act(H, k2);
    example.expect("H K2", "A X");
    example.act(H, example.removal(X));
    example.expect("A H K2", "");
}

#[test]
fn two_devices_that_remove_each_other() {
    let mut example = Example::new();
    example.act_blindly(A, example.removal(H));
    example.act_blindly(H, example.removal(A));
    example.expect("K0 X", "A H");
    example.act(K0, example.removal(H));
    example.expect("A K0 X", "");
}

#[test]
fn a_friend_takes_part_in_a_quarrel() {
    let mut example = Example::new();
    let friend = example.somebody("F", false);
    let added = example.act_blindly(H, What::Add(friend));
    let known = example.before | one(added);
    example.act_with(friend, known, example.removal(A));
    example.act_blindly(A, example.removal(H));
    example.expect("K0 X", "A F H");
}

#[test]
fn two_recoveries_at_the_same_time() {
    let mut example = Example::new();
    for name in ["M", "N"] {
        let new = example.somebody(name, false);
        example.act_blindly(K0, What::Add(new));
    }
    example.expect("A H K0 M N X", "");
}

#[test]
fn two_new_kits_at_the_same_time() {
    let mut example = Example::new();
    for (who, name) in [(A, "K1"), (H, "K2")] {
        let kit = example.new_kit(name, &[K0]);
        example.act_blindly(who, kit);
    }
    example.expect("A H K1 K2 X", "");
}

#[test]
fn two_new_vault_keys_after_the_same_removal() {
    let mut example = Example::new();
    for (who, key) in [(A, 1), (H, 2)] {
        let removal = example.act_blindly(who, example.removal(X));
        let known = example.before | one(removal);
        example.act_with(who, known, What::NewKey(key));
    }
    example.expect("A H K0", "");
    let clean = example.membership().epochs.into_iter();
    let clean: Vec<bool> = clean.map(|epoch| epoch.is_clean).collect();
    assert_eq!(clean, [false, true, true]);
}
