//! Details of the rules that are easy to get wrong, and that the examples in the design don't show.

use super::reference::{Act, Change, FIRST_DEVICE, FIRST_KEY, Signer};
use super::set::Set;
use super::story::Story;

/// Rule 3. Each of these changes would be fine without the one thing that is wrong with it.
#[test]
fn a_wrong_change_is_thrown_away_with_all_that_names_it() {
    let mut story = Story::new();
    let (of_x, of_h) = (story.saves("X"), story.saves("H"));
    let (h, x, k0) = (story.signer("H"), story.signer("X"), story.signer("K0"));
    let (nobody, new_kit) = (story.history.device("N"), story.history.kit("K1"));
    let is_thrown_away = |by: Signer, act: &Act, make_wrong: &dyn Fn(&mut Change)| {
        let mut history = story.history.clone();
        let mut change = history.as_the_program_signs(by, history.all(), act.clone());
        make_wrong(&mut change);
        let place = history.push(change);
        let next = history.as_the_program_signs(FIRST_DEVICE, history.all(), Act::Save);
        let next = history.push(next);
        let is_refused = history.is_refused(place);
        assert_eq!(history.is_refused(next), is_refused, "it names the other");
        is_refused
    };

    let nothing_wrong = |_: &mut Change| {};
    assert!(!is_thrown_away(x, &Act::Save, &nothing_wrong));
    let wrong: [&dyn Fn(&mut Change); 6] = [
        &|change| change.broken = true,
        &|change| change.number += 1,
        &|change| change.number -= 1,
        &|change| change.prev = change.prev.with(of_h),
        &|change| change.seen = change.seen.with(of_x),
        // Now it does not know that A has added X.
        &|change| (change.number, change.prev, change.seen) = (1, Set::EMPTY, Set::EMPTY),
    ];
    for (place, make_wrong) in wrong.into_iter().enumerate() {
        assert!(is_thrown_away(x, &Act::Save, make_wrong), "{place}");
    }

    // Only changes of those that are named can be the last ones that count.
    let last = Set::one(of_x);
    let replaces = |who| Act::NewKit {
        kit: new_kit,
        old: vec![(who, last)],
    };
    assert!(!is_thrown_away(
        h,
        &Act::Remove { who: x, last },
        &nothing_wrong
    ));
    assert!(is_thrown_away(
        x,
        &Act::Remove { who: h, last },
        &nothing_wrong
    ));
    assert!(!is_thrown_away(h, &replaces(x), &nothing_wrong));
    assert!(is_thrown_away(h, &replaces(k0), &nothing_wrong));

    // Nobody has added this one.
    assert!(is_thrown_away(nobody, &Act::Save, &nothing_wrong));
}

/// Every change that is signed with a kit is taken in, also if it only does something for a device.
/// Otherwise, old and new versions could disagree about an action that only the new one knows. The
/// one would throw the change away with all that names it, and the other one would not.
#[test]
fn a_kit_can_sign_everything_but_not_everything_does_something() {
    let mut story = Story::new();
    let key = FIRST_KEY + 1;
    let mut signed = vec![story.adds_with("K0", "A", "N")];
    let new_key = Act::NewKey { key, proof: true };
    for act in [Act::Save, Act::Unknown, new_key.clone()] {
        signed.push(story.signs("K0", "A", act));
    }
    signed.push(story.saves("A"));
    story.check("A H K0 N X", "");
    assert!(
        signed
            .into_iter()
            .collect::<Set>()
            .is_part_of(story.brain().counting())
    );
    assert!(!story.brain().is_key(key));
    story.signs("A", "A", new_key);
    assert!(story.brain().is_key(key));
}

/// Rule 4: "And it never hits itself." So a computer can remove itself, and nobody contests that.
#[test]
fn a_computer_can_remove_itself() {
    let mut story = Story::with(&[]);
    let removal = story.removes_until("A", "A", "A", Set::EMPTY);
    story.check("K0", "");
    assert!(story.brain().counting().contains(removal));
}

/// Rule 4: "those before them in the same log, which means along `prev`". X exists twice, and H has
/// seen what one of the two has signed. The other one has seen that of H. An honest program would
/// tie both branches together, but this one keeps quiet about the first. So nobody who names only
/// the second one as the last that counts gets the first one with it.
#[test]
fn a_branch_that_a_cut_does_not_mention_is_hit() {
    let mut story = Story::new();
    let hidden = story.saves("X");
    story.hears_everything("H");
    let of_h = story.saves("H");
    let change = Change {
        by: story.signer("X"),
        number: 1,
        prev: Set::EMPTY,
        seen: Set::one(of_h),
        act: Act::Save,
        at: 0,
        broken: false,
    };
    let last = story.history.push(change);
    assert!(story.history.has_seen(last, hidden));
    story.hears_everything("A");
    story.removes_until("A", "A", "X", Set::one(last));
    let counting = story.brain().counting();
    assert!(counting.contains(last) && counting.contains(of_h));
    assert!(!counting.contains(hidden));
}

/// Rule 4: "A kit in the place of a device means nobody, and so does a device in the place of a
/// kit."
#[test]
fn a_kit_in_the_place_of_a_device_means_nobody() {
    let mut story = Story::new();
    story.removes_until("A", "A", "K0", Set::EMPTY);
    let h_as_a_kit = vec![(story.signer("H"), Set::EMPTY)];
    story.makes_kit_in_place_of("A", "K1", h_as_a_kit);
    story.check("A H K0 K1 X", "");
}

/// Rule 9: "The id of a key is no secret", so whoever announces one has to prove that they have it.
#[test]
fn a_key_needs_the_right_proof() {
    for proof in [true, false] {
        let mut story = Story::new();
        let key = FIRST_KEY + 1;
        story.signs("X", "X", Act::NewKey { key, proof });
        assert_eq!(story.brain().is_key(key), proof);
    }
}

/// Rule 9: A removes X and makes a new key. H has not heard of the removal, and has not got that key
/// either, so its proof is wrong.
#[test]
fn a_wrong_proof_does_not_spoil_a_key() {
    let mut story = Story::new();
    story.removes("A", "X");
    let key = story.makes_key("A");
    story.signs("H", "H", Act::NewKey { key, proof: false });
    assert!(story.brain().is_clean(key));
    story.check("A H K0", "");
}

/// Rule 9: "If several announcements of a key count, all of them have to pass." A gave this key to
/// X, because A had not heard yet that H had removed X. It does not help to announce it once more.
#[test]
fn a_key_does_not_get_clean_again() {
    let mut story = Story::new();
    let key = story.makes_key("A");
    story.removes("H", "X");
    assert!(!story.brain().is_clean(key));
    story.hears_everything("A");
    story.signs("A", "A", Act::NewKey { key, proof: true });
    assert!(!story.brain().is_clean(key));
    let other = story.makes_key("A");
    assert_eq!(story.brain().clean_keys(), Set::one(other));
}
