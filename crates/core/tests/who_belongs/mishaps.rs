//! What happens to honest people who lose a computer, find it again, are offline for long, remove
//! the wrong one, or use a kit twice. No thief takes part in any of this, apart from the one that is
//! removed.
//!
//! The rules can't tell these people from a thief. So the program has to keep them out of trouble,
//! and each of these stories shows a trouble.

use super::properties;
use super::reference::{Act, Brain, History};
use super::search::{A_THEFT, News, Setting, all_histories};
use super::set::Set;
use super::steps;
use super::story::Story;

const HONEST_PEOPLE: Setting = Setting {
    a_thief: false,
    no_mistakes: false,
    ..A_THEFT
};

/// If a computer hears of everything before it signs a change about members, and if everybody else
/// hears of that change before they sign one, then everything is as simple as it looks.
#[test]
fn whoever_is_online_gets_what_they_ask_for() {
    for computers in [1, 2] {
        let setting = Setting {
            steps: steps(3),
            computers,
            news: News::Fast,
            ..HONEST_PEOPLE
        };
        let histories = all_histories(setting, &mut |world| {
            let result = properties::everybody_gets_what_they_ask_for(&world.history);
            if let Err(problem) = result {
                panic!("{problem}\n{world}");
            }
        });
        println!("{setting:?}: {histories} histories");
    }
}

/// As long as one kit belongs, the person can always get in again. There is only one way to lose all
/// of them: a new kit that was made while somebody else signed something, too.
#[test]
fn only_a_new_kit_at_a_bad_moment_locks_honest_people_out() {
    let mut without_a_kit = 0;
    for computers in [1, 2] {
        let setting = Setting {
            steps: steps(3),
            computers,
            ..HONEST_PEOPLE
        };
        let histories = all_histories(setting, &mut |world| {
            let history = &world.history;
            let members = Brain::of(history, history.all()).members();
            if members.iter().any(|signer| history.is_kit(signer)) {
                return;
            }
            without_a_kit += 1;
            assert!(is_a_kit_made_at_a_bad_moment(history), "\n{world}");
        });
        println!("{setting:?}: {histories} histories");
    }
    assert!(without_a_kit > 0, "nothing to check");
}

/// Whether there is a new kit and another change that have not seen each other.
fn is_a_kit_made_at_a_bad_moment(history: &History) -> bool {
    let all = history.all();
    let mut kits = all
        .iter()
        .filter(|change| matches!(history.change(*change).act, Act::NewKit { .. }));
    kits.any(|kit| {
        let mut others = all.without(Set::one(kit).or(history.past(kit))).iter();
        others.any(|other| !history.has_seen(other, kit))
    })
}

/// A makes a new kit without a connection, and is lost. The old paper still works, so the person
/// restores the brain with it. Weeks later, A is found and sends what it had signed.
#[test]
fn a_new_kit_that_arrives_late_locks_everybody_out() {
    let mut story = Story::with(&[]);
    story.makes_kit("A", "K1");
    story.buys("N");
    story.removes_with("K0", "N", "A");
    story.adds_with("K0", "N", "N");
    story.check_for("N", "K0 N", "");
    story.check("", "A K0 K1 N");
}

/// The way out: a new kit does not replace the old one before everybody can have heard of it. As
/// long as it names nobody, it can't do any harm.
#[test]
fn a_new_kit_that_replaces_nothing_yet_does_no_harm() {
    let mut story = Story::with(&[]);
    story.makes_kit_in_place_of("A", "K1", Vec::new());
    story.buys("N");
    story.removes_with("K0", "N", "A");
    story.adds_with("K0", "N", "N");
    story.check("K0 N", "");
}

/// Later, when that has surely arrived, the same kit is announced once more, now in place of the
/// old one. If this arrives late, it locks N out again. But the new kit was there before all that,
/// so the person can end it with the other paper.
#[test]
fn a_new_kit_in_two_steps_always_leaves_one_that_works() {
    let mut story = Story::with(&[]);
    story.makes_kit_in_place_of("A", "K1", Vec::new());
    story.buys("N");
    story.hears_everything("N");
    let kit = story.signer("K1");
    let old = vec![(story.signer("K0"), Set::EMPTY)];
    story.signs("A", "A", Act::NewKit { kit, old });
    let arrived = story.without_choice("K0", "N", "A");
    story.removes_until("K0", "N", "A", arrived);
    story.adds_with("K0", "N", "N");
    story.check_for("N", "K0 K1 N", "");
    story.check("K1", "A K0 N");
    story.removes_until("K1", "N", "A", arrived);
    story.check("K0 K1 N", "");
}

/// The person uses the kit on two new computers at once. That works. But then each of them makes a
/// new kit before it has heard of the other.
#[test]
fn two_recoveries_that_both_make_a_new_kit_lock_everybody_out() {
    let mut story = Story::with(&[]);
    for new in ["M", "N"] {
        story.buys(new);
        story.removes_with("K0", new, "A");
        story.adds_with("K0", new, new);
    }
    story.check("K0 M N", "");
    story.makes_kit("M", "K1");
    story.check("K1 M", "");
    story.makes_kit("N", "K2");
    story.check("", "A K0 K1 K2 M N");
}

/// A does not know that H has just made a new kit, and removes H because it is old. Now the person
/// has two papers, and none of them works. If A is lost before somebody notices, everything is lost.
#[test]
fn removing_the_computer_that_made_the_kit_leaves_no_kit() {
    let mut story = Story::new();
    story.makes_kit("H", "K1");
    story.removes("A", "H");
    story.check("A X", "K0");
}

/// A and H remove each other. The person sits at A and ends it with the kit: H has to go. If
/// everything counts that has arrived from H, then so does its removal of A. So `last` "ends before
/// the first cut of that device that is against the one who signs now, against this computer, or
/// against somebody whom the person keeps". H has done nothing to the kit, but to this computer.
#[test]
fn without_a_choice_the_kit_brings_this_computer_back() {
    let mut story = Story::new();
    story.removes("A", "H");
    story.removes("H", "A");
    story.check("K0 X", "A H");
    story.hears_everything("A");
    let mut other = story.clone();
    let last = story.without_choice("K0", "A", "H");
    story.removes_until("K0", "A", "H", last);
    story.check("A K0 X", "");
    let everything = other.history.log(other.signer("H"));
    let everything = other.history.log_ends(everything);
    other.removes_until("K0", "A", "H", everything);
    other.check("K0 X", "A");
}

/// H was removed by mistake. The person takes the kit and undoes that, by removing A from before
/// that moment. But A had also removed the stolen X after that, and X is in again.
#[test]
fn undoing_one_removal_undoes_all_later_ones() {
    let mut story = Story::new();
    story.removes("A", "H");
    story.removes("A", "X");
    story.check("A K0", "");
    story.hears_everything("H");
    story.removes_with("K0", "H", "A");
    story.check("H K0 X", "");
}

/// A removes the stolen X without a connection, and breaks. The person restores the brain and says
/// that A is gone. Then the disk of A is rescued, and its removal arrives. It is void, nobody is
/// told, and no reason is left that could be shown next to X.
#[test]
fn a_removal_that_the_kit_never_heard_of_is_void() {
    let mut story = Story::new();
    let removal = story.removes("A", "X");
    story.removes_with("K0", "H", "A");
    story.check("H K0 X", "");
    let brain = story.brain();
    assert!(brain.reasons(story.signer("X")).is_empty());
    assert!(!brain.counting().contains(removal));
    // It is the same for a removal by somebody whom A has added.
    let mut story = Story::new();
    story.adds("A", "N");
    story.removes("N", "X");
    story.removes_with("K0", "H", "A");
    story.check("H K0 X", "");
}

/// The person adds the new laptop N with the old one, H, and sells H. Then they remove H on A, which
/// has not been online since. So A does not know about N, and N is out, with all that it wrote. The
/// same happens if the storage is not up to date when the person restores the brain.
#[test]
fn removing_the_old_computer_can_shut_out_the_new_one() {
    let mut story = Story::new();
    story.adds("H", "N");
    let written = story.saves("N");
    story.removes("A", "H");
    story.check("A K0 X", "");
    // A knows the key of N now, and can bring it in once more, without a code and a new id. But
    // what N wrote before that has not seen it, and stays void.
    story.hears_everything("A");
    story.adds_again("A", "N");
    story.check("A K0 N X", "");
    assert!(!story.brain().counting().contains(written));
}

/// H was away for weeks, and its agents have saved a lot. The person believes that H is gone, and
/// removes it on A. Then it turns up, and is added again. It is N now, because it gets a new id. But
/// what it had not sent before is signed with the old one, and stays void.
#[test]
fn what_a_removed_computer_had_not_sent_is_lost() {
    let mut story = Story::new();
    let written = story.saves("H");
    let arrived = story.without_choice("A", "A", "H");
    story.removes_until("A", "A", "H", arrived);
    story.adds("A", "N");
    story.check("A K0 N X", "");
    assert!(!story.brain().counting().contains(written));
}

/// The rules expect that everybody hears of everything in the end. But "new files are only encrypted
/// with a key that is clean", and nobody gives such a key to somebody who is out. So if A and H
/// remove each other, neither of them can ever read what the other one has signed, not even that it
/// was removed. Both go on and everything looks fine there, but nothing that they save counts for
/// anybody else.
#[test]
fn whoever_is_out_does_not_hear_of_it() {
    let mut story = Story::new();
    for (one, other) in [("A", "H"), ("H", "A")] {
        story.removes(one, other);
        let key = story.makes_key(one);
        let brain = story.brain_of(one);
        assert_eq!(brain.clean_keys(), Set::one(key));
        assert!(!brain.belongs(story.signer(other)));
    }
    story.check_for("A", "A K0 X", "");
    story.check_for("H", "H K0 X", "");
    // X gets both keys and could tell them. But for X, both of them are out.
    story.hears_everything("X");
    story.check_for("X", "K0 X", "A H");
}

/// A makes a new vault key, and H writes a file with it. Then the person finds out that A had been
/// stolen before that. So the key is none of the brain any more, and a new computer or kit does not
/// get it. But the file still counts, and nobody else can open it.
#[test]
fn a_file_can_need_a_key_that_nobody_gets_any_more() {
    let mut story = Story::new();
    let removal = story.removes("A", "X");
    let key = story.makes_key("A");
    story.hears_everything("H");
    assert!(story.brain().is_clean(key));
    let file = story.saves("H");
    story.removes_until("H", "H", "A", Set::one(removal));
    assert!(story.brain().counting().contains(file));
    assert!(!story.brain().is_key(key));
}

/// Somebody had copied the kit and added F with it. The person does not know that yet, and restores
/// the brain with the same kit. Then the new computer N replaces the kit from before the theft. But
/// N was brought in after that, so it cuts itself off, and nobody is left.
#[test]
fn going_back_to_before_the_theft_can_cut_off_the_own_branch() {
    let mut story = Story::with(&[]);
    story.adds_with("K0", "A", "F");
    story.buys("N");
    story.hears_everything("N");
    story.removes_with("K0", "N", "A");
    story.adds_with("K0", "N", "N");
    story.check("F K0 N", "");
    let mut other = story.clone();
    let before_the_theft = Set::EMPTY;
    let old = vec![(story.signer("K0"), before_the_theft)];
    story.makes_kit_in_place_of("N", "K1", old);
    story.check("", "A F K0 K1 N");
    // It works if everything counts that has arrived from K0. Then F has to be removed, too.
    other.makes_kit("N", "K1");
    other.removes("N", "F");
    other.check("K1 N", "");
}

/// B was added by A, C by B, and D by C. If the ground of all that is gone, then this is the reason
/// for each of them, no matter how far away it is.
#[test]
fn a_reason_can_be_far_away() {
    let mut story = Story::with(&[]);
    story.adds("A", "B");
    story.adds("B", "C");
    story.adds("C", "D");
    let removal = story.removes_with("K0", "A", "A");
    story.check("K0", "");
    for name in ["B", "C", "D"] {
        let reasons = story.brain().reasons(story.signer(name));
        assert_eq!(reasons, Set::one(removal), "{name}");
    }
}
