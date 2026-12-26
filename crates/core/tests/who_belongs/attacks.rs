//! What a thief can do in a few steps, and what never works.

use super::properties;
use super::reference::Act;
use super::search::{A_THEFT, Setting, all_histories, parts};
use super::set::Set;
use super::steps;
use super::story::Story;

/// Look at all histories of this kind, and check everything that has to be true. Everything that one
/// computer can know at some moment is a history of its own, so this covers that as well.
fn try_everything(setting: Setting) {
    let mut counts = [0; 7];
    let histories = all_histories(setting, &mut |world| {
        let history = &world.history;
        let all = history.all();
        let newest_first: Vec<usize> = (0..history.len()).rev().collect();
        let checks = [
            properties::there_is_one_result(history, all, &newest_first),
            properties::the_rules_fit_together(history, all),
            properties::the_removed_stay_out(world, all),
            properties::whoever_is_out_can_only_shut_out(history, all),
            properties::a_kit_ends_a_quarrel(world, all),
            properties::a_quarrel_can_be_ended(world),
            properties::no_clean_key_can_be_in_wrong_hands(history, parts(history, Set::EMPTY)),
        ];
        for (check, count) in checks.into_iter().zip(&mut counts) {
            match check {
                Ok(is_checked) => *count += usize::from(is_checked),
                Err(problem) => panic!("{problem}\n{world}"),
            }
        }
    });
    println!("{setting:?}: {histories} histories, checked {counts:?}");
    assert!(counts.iter().all(|count| *count > 0), "nothing to check");
}

#[test]
fn a_thief_with_a_computer_never_gets_in_again() {
    try_everything(Setting {
        steps: steps(3),
        a_new_key: true,
        ..A_THEFT
    });
}

#[test]
fn a_thief_with_a_computer_and_a_kit_never_gets_in_again() {
    try_everything(Setting {
        steps: steps(2),
        a_stolen_kit: true,
        a_new_key: true,
        ..A_THEFT
    });
}

#[test]
fn it_makes_no_difference_if_a_computer_exists_twice() {
    try_everything(Setting {
        steps: steps(2),
        a_copy: true,
        a_new_key: true,
        ..A_THEFT
    });
}

#[test]
fn a_person_who_makes_mistakes_lets_nobody_in() {
    try_everything(Setting {
        steps: steps(2),
        a_stolen_kit: true,
        no_mistakes: false,
        a_new_key: true,
        ..A_THEFT
    });
}

/// "A removal with a kit is final", but only as long as nobody has replaced the kit. A thief can do
/// that at any time, also after the removal. Then everything that the kit had ended begins again.
#[test]
fn a_thief_can_still_take_the_kit_away_after_it_ended_the_quarrel() {
    let mut story = Story::new();
    story.removes("X", "A");
    story.removes_with("K0", "H", "X");
    story.check("A H K0", "");
    story.hears_everything("X");
    let nothing_counts = vec![(story.signer("K0"), Set::EMPTY)];
    story.makes_kit_in_place_of("X", "K1", nothing_counts);
    story.check("H", "A K0 K1 X");
    // Nobody has named H so far, so H can end it.
    story.hears_everything("H");
    story.removes("H", "X");
    story.check("A H K0", "");
}

/// "Whoever is out can only shut out." This is true for members, but not for contents. X has written
/// something bad, and A has deleted it. Then A removes X, and does not choose what still counts,
/// because nothing bad is left. Now the thief says that A was shut out before that. So the deletion
/// does not count any more, and the bad text is there again, for H and for the agents on H.
///
/// In the same way, everything can be brought back that somebody ever deleted, rejected, replaced
/// or closed, because the thief can choose any time in the past.
#[test]
fn whoever_is_out_can_bring_back_what_was_deleted() {
    let mut story = Story::new();
    let bad_text = story.saves("X");
    story.hears_everything("A");
    let deletion = story.saves("A");
    let everything = story.without_choice("A", "A", "X");
    story.removes_until("A", "A", "X", everything);
    story.check("A H K0", "");
    assert!(story.brain().counting().contains(deletion));
    story.removes("X", "A");
    story.check("H K0", "A X");
    assert!(story.brain().counting().contains(bad_text));
    assert!(!story.brain().counting().contains(deletion));
}

/// What a kit may not sign is thrown away, with everything that names it. An action that only a
/// newer version knows is taken in. So the same change is taken in by an old version and thrown
/// away by a new one, and all that honest computers with the old version sign from then on, too.
/// For that, a thief needs no more than a kit that they made themselves on a computer that is out.
#[test]
fn a_kit_can_divide_old_and_new_versions() {
    let what_h_signs_is_taken_in = |act: Act| {
        let mut story = Story::new();
        story.removes("A", "X");
        story.makes_kit("X", "K1");
        story.signs_whatever_happens("K1", "X", act);
        story.hears_everything("H");
        let change = story.signs_whatever_happens("H", "H", Act::Save);
        !story.history.is_refused(change)
    };
    assert!(what_h_signs_is_taken_in(Act::Unknown), "in the old version");
    assert!(!what_h_signs_is_taken_in(Act::Save), "in one that knows it");
}
