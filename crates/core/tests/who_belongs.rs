//! Checks the rules of "Who belongs to the brain" in `docs/design.md`, independently of the code.
//!
//! `reference.rs` works the rules out word by word, and `program.rs` what honest computers sign. The
//! others try that on many histories: random ones (`histories.rs`), all short ones (`search.rs`),
//! and some that are told by hand (`story.rs`). `properties.rs` says what has to be true for them.
//! `attacks.rs` is about thieves, `mishaps.rs` about honest people, and `details.rs` about parts of
//! the rules that the examples in the design don't show.
//!
//! Up to here, nothing of that needs the real code, and `reference.rs` was written without a look at it.
//! `real.rs` writes the same histories with real keys and signatures, `compare.rs` compares what the
//! real code makes of them, and `agreement.rs` does that for all of the histories. `bytes.rs` is about
//! changes that are damaged or forged, and about the limits.
//!
//! The rest is about whole computers that share a storage. `office.rs` has several of them, and
//! `storage.rs` makes trouble. `truth.rs` tells the reference what they sign, and `library.rs` knows who
//! can read what. `syncing.rs` lets them work at random and says what has to be true in the end,
//! `tidying.rs` tries every moment of one exchange, `flooding.rs` fills the brain as a thief would,
//! and `undoing.rs` tells what is not as good as it could be when a removal undoes others.
//!
//! These variables make a run longer:
//!
//! - `WHO_BELONGS_HISTORIES`: how many random histories there are. `WHO_BELONGS_SEED` is the first
//!   one. A failure prints its seed. The tests with files look at every fifth of them, and those with
//!   whole computers only at every fiftieth or hundredth.
//! - `WHO_BELONGS_MORE_STEPS`: how much longer the short histories are. They have 2 or 3 steps
//!   otherwise. One step more takes about 50 times as long.

#[path = "who_belongs/agreement.rs"]
mod agreement;
#[path = "who_belongs/attacks.rs"]
mod attacks;
#[path = "who_belongs/bytes.rs"]
mod bytes;
mod common;
#[path = "who_belongs/compare.rs"]
mod compare;
#[path = "who_belongs/details.rs"]
mod details;
#[path = "who_belongs/flooding.rs"]
mod flooding;
#[path = "who_belongs/histories.rs"]
mod histories;
#[path = "who_belongs/library.rs"]
mod library;
#[path = "who_belongs/mishaps.rs"]
mod mishaps;
#[path = "who_belongs/office.rs"]
mod office;
#[path = "who_belongs/program.rs"]
mod program;
#[path = "who_belongs/properties.rs"]
mod properties;
#[path = "who_belongs/real.rs"]
mod real;
#[path = "who_belongs/reference.rs"]
mod reference;
#[path = "who_belongs/search.rs"]
mod search;
#[path = "who_belongs/set.rs"]
mod set;
#[path = "who_belongs/storage.rs"]
mod storage;
#[path = "who_belongs/story.rs"]
mod story;
#[path = "who_belongs/syncing.rs"]
mod syncing;
#[path = "who_belongs/tidying.rs"]
mod tidying;
#[path = "who_belongs/truth.rs"]
mod truth;
#[path = "who_belongs/undoing.rs"]
mod undoing;

use histories::{Dice, EVERYTHING, Plan, World};
use story::Story;

fn from_environment(name: &str) -> Option<usize> {
    let text = std::env::var(name).ok()?;
    Some(text.parse().expect("a number"))
}

/// The seeds of the random histories to look at.
fn seeds() -> std::ops::Range<usize> {
    let first = from_environment("WHO_BELONGS_SEED").unwrap_or(0);
    let count = from_environment("WHO_BELONGS_HISTORIES").unwrap_or(100);
    first..first + count
}

/// How many steps the short histories have.
fn steps(usual: usize) -> usize {
    usual + from_environment("WHO_BELONGS_MORE_STEPS").unwrap_or(0)
}

#[test]
fn the_examples_in_the_design_come_out_as_they_stand_there() {
    // A removes X. H has not seen that, and removes A.
    let mut story = Story::new();
    story.removes("A", "X");
    story.removes("H", "A");
    story.check("H K0", "X");
    // ... then H sees it, and removes A once more.
    story.hears_everything("H");
    story.removes("H", "A");
    story.check("H K0 X", "");

    // A removes X. K0 removes A, without having seen that.
    let mut story = Story::new();
    story.removes("A", "X");
    story.removes_with("K0", "H", "A");
    story.check("H K0 X", "");

    // A removes X and makes the kit K1. X has not seen that, and removes A.
    let mut story = Story::new();
    story.removes("A", "X");
    story.makes_kit("A", "K1");
    story.removes("X", "A");
    story.check("H", "A K0 K1 X");
    // ... then H makes the kit K2 in place of K0 and K1.
    story.hears_everything("H");
    story.makes_kit("H", "K2");
    story.check("H K2", "A X");
    // ... and H removes X.
    story.removes("H", "X");
    story.check("A H K2", "");

    // A and H remove each other.
    let mut story = Story::new();
    story.removes("A", "H");
    story.removes("H", "A");
    story.check("K0 X", "A H");
    // ... then K0 removes H.
    story.hears_everything("A");
    story.removes_with("K0", "A", "H");
    story.check("A K0 X", "");

    // H adds F, F removes A, and A removes H without having seen that.
    let mut story = Story::new();
    story.adds("H", "F");
    story.removes("F", "A");
    story.removes("A", "H");
    story.check("K0 X", "A F H");

    // K0 adds M and, at the same time on another computer, N.
    let mut story = Story::new();
    story.adds_with("K0", "A", "M");
    story.adds_with("K0", "H", "N");
    story.check("A H K0 M N X", "");

    // A makes the kit K1 in place of K0, and H makes K2 in the same way at the same time.
    let mut story = Story::new();
    story.makes_kit("A", "K1");
    story.makes_kit("H", "K2");
    story.check("A H K1 K2 X", "");

    // "If A and H both remove X at the same time, and each of them makes a new vault key, then both
    // keys are clean. The first one is not."
    let mut story = Story::new();
    story.removes("A", "X");
    story.removes("H", "X");
    let keys = [story.makes_key("A"), story.makes_key("H")];
    assert_eq!(story.brain().clean_keys(), keys.into_iter().collect());
}

/// Look at a history as a whole, and at parts of it that one computer can know at some moment.
/// Count how often there was something to check.
fn check_all(world: &World, dice: &mut Dice, counts: &mut [usize; 6]) -> Result<(), String> {
    let history = &world.history;
    let mut views = vec![history.all()];
    views.extend(world.computers.iter().map(|computer| computer.view));
    for _ in 0..4 {
        views.push(history.with_past(dice.some_of(history.all())));
    }
    for view in views {
        let checks = [
            properties::there_is_one_result(history, view, &dice.shuffled(view)),
            properties::the_rules_fit_together(history, view),
            properties::the_removed_stay_out(world, view),
            properties::whoever_is_out_can_only_shut_out(history, view),
            properties::a_kit_ends_a_quarrel(world, view),
            properties::nobody_who_is_out_has_a_clean_key(world, view),
        ];
        for (check, count) in checks.into_iter().zip(&mut *counts) {
            *count += usize::from(check?);
        }
    }
    Ok(())
}

#[test]
fn whatever_thieves_do_they_never_get_in_again() {
    let mut counts = [0; 6];
    let mut new_keys = 0;
    for seed in seeds() {
        let mut dice = Dice::new(seed as u64);
        let mut world = World::random(&mut dice, &EVERYTHING);
        let mut check = |world: &World, dice: &mut Dice| {
            if let Err(problem) = check_all(world, dice, &mut counts) {
                panic!("seed {seed}: {problem}\n{world}");
            }
        };
        check(&world, &mut dice);
        // "A thief gains nothing by showing different things to different devices, because everybody
        // gets all of it in the end."
        let all_at_once = dice.chance(50);
        world.everything_arrives(all_at_once);
        check(&world, &mut dice);
        // Now the thieves send one more thing after the other.
        for _ in 0..5 {
            let before = world.clone();
            world.evil_change(&mut dice);
            world.everything_arrives(all_at_once);
            match properties::new_keys_have_a_reason(&before, &world) {
                Ok(is_checked) => new_keys += usize::from(is_checked),
                Err(problem) => panic!("seed {seed}: {problem}\n{world}"),
            }
        }
        check(&world, &mut dice);
    }
    println!("checked {counts:?}, and {new_keys} times new vault keys");
    let was_there_something = counts.iter().all(|count| *count > 0) && new_keys > 0;
    assert!(was_there_something, "nothing to check");
}

/// Computers that exist twice or are offline for long, two kits, two recoveries at once: nothing of
/// that is a problem as long as nobody is removed.
#[test]
fn nothing_gets_lost_in_peace() {
    let peace = Plan {
        thefts: 0,
        kits_are_stolen: false,
        removals: false,
        honest_are_removed: false,
        kits_wait_for_news: true,
        ..EVERYTHING
    };
    for seed in seeds() {
        let mut dice = Dice::new(seed as u64);
        let mut world = World::random(&mut dice, &peace);
        world.everything_arrives(dice.chance(50));
        let history = &world.history;
        let result = properties::nothing_is_lost(history)
            .and_then(|_| properties::everybody_gets_what_they_ask_for(history));
        if let Err(problem) = result {
            panic!("seed {seed}: {problem}\n{world}");
        }
    }
}
