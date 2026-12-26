//! Checks who belongs to the brain against the rules in `docs/design.md`.
//!
//! [`slow::Slow`] follows the words of the rules one by one. The program has to come to the same
//! result for thousands of made-up histories, in whatever order the changes have arrived.

mod design;
mod history;
mod slow;
mod theft;

use std::ops::Range;

use history::{Random, any_history, has};
use slow::Slow;

fn compare(seeds: Range<u64>) {
    let trials = 2 * usize::try_from(seeds.end - seeds.start).unwrap();
    let (mut taken_back, mut quarrels, mut old_keys, mut clean_keys) = (0, 0, 0, 0);
    // Keys that are clean although their makers had not heard of a cut that holds.
    let mut lucky_keys = 0;
    for seed in seeds {
        let mut random = Random(seed);
        let size = 3 + random.below(38);
        let history = any_history(&mut random, size);
        let all = history.all();
        let part = history.with_past(random.some(all, 40));
        for among in [all, part] {
            println!("seed {seed}, changes {among:b}");
            let real = history.compute(among, &mut random);
            assert_eq!(real, history.compute(among, &mut random), "another order");
            let slow = Slow::new(&history, among);
            let truth = slow.compare(&real);
            taken_back += usize::from(truth.taken_back != 0);
            quarrels += usize::from(real.members.keys().any(|id| real.is_contested(id)));
            old_keys += usize::from(real.epochs.iter().any(|epoch| !epoch.is_clean));
            clean_keys += usize::from(real.epochs.iter().any(|epoch| epoch.is_clean));
            let mut clean = real.epochs.iter().filter(|epoch| epoch.is_clean);
            lucky_keys += usize::from(clean.any(|epoch| {
                let past = theft::announcement(epoch).map_or(0, |n| history.changes[n].past);
                slow.holding(&truth).any(|cut| !has(past, cut))
            }));
        }
    }
    println!("{trials}: {taken_back} {quarrels} {old_keys} {clean_keys} {lucky_keys}");
    // Make sure that these histories are not all boring.
    for count in [taken_back, quarrels, old_keys, clean_keys, lucky_keys] {
        assert!(count > trials / 20);
    }
}

#[test]
fn the_program_follows_the_rules() {
    compare(0..1500);
}

/// Takes a while: `cargo test --release -p mytopus-core --test rules -- --ignored`.
#[test]
#[ignore = "takes minutes"]
fn the_program_follows_the_rules_in_many_more_cases() {
    compare(1_000_000..1_200_000);
}

fn tell_stories(seeds: Range<u64>) {
    let trials = usize::try_from(seeds.end - seeds.start).unwrap();
    let mut counts = theft::Counts::default();
    for seed in seeds {
        println!("seed {seed}");
        theft::tell(seed, &mut counts);
    }
    let theft::Counts {
        kit_decided,
        computer_decided,
        key_of_somebody_out,
    } = counts;
    println!("{trials}: {kit_decided} {computer_decided} {key_of_somebody_out}");
    for count in [kit_decided, computer_decided, key_of_somebody_out] {
        assert!(count > trials / 20);
    }
}

#[test]
fn a_thief_gets_no_new_key_and_no_say() {
    tell_stories(0..200);
}

/// Takes a while, too.
#[test]
#[ignore = "takes minutes"]
fn a_thief_gets_no_new_key_and_no_say_in_many_more_cases() {
    tell_stories(1_000_000..1_050_000);
}
