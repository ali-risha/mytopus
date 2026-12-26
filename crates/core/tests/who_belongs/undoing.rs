//! A removal can undo others. These stories are about what could come back or go away by that
//! although the person has not said a word about it.

use std::collections::BTreeSet;
use std::thread::sleep;
use std::time::Duration;

use mytopus_core::op::Action;
use mytopus_core::setup::remove_computer;
use mytopus_core::store::{Incoming, Store};

use super::compare::Check;
use super::library::Reader;
use super::office::Office;
use super::real::{Real, start};
use super::reference::Signer;
use super::set::Set;
use super::story::Story;

/// Somebody has heard of everything, and removes another one from before the quarrel. Returns whom
/// the program removes in the same step, with the last changes of each one that still count.
fn removes_as_the_program(story: &mut Story, who: &str, other: &str) -> Vec<(Signer, Set)> {
    story.hears_everything(who);
    let known = story.history.all();
    let removal = story.removes(who, other);
    let real = Real::new(&story.history, false);
    let me = story.signer(who);
    let dir = tempfile::tempdir().unwrap();
    let key = real.holder(me).secret.clone();
    let mut store = Store::create(dir.path(), key, &start().signed).unwrap();
    let incoming = Incoming {
        ops: known.iter().map(|change| real.signed(change)).collect(),
        ..Incoming::default()
    };
    store.ingest(incoming).unwrap();
    let first = real.op(removal).action.clone();
    let nobody_is_back = BTreeSet::new();
    let actions = store.removals(real.id(me), first.clone(), &nobody_is_back);
    assert_eq!(actions[0], first);
    let others = actions[1..].iter().map(|action| match action {
        Action::DeviceRemove { device, last } => {
            let who = real.signer(device).expect("somebody in this story");
            (who, real.places(last))
        }
        other => panic!("this is no removal: {other:?}"),
    });
    others.collect()
}

/// "Whoever would come in again by that without a word of the person is shut out once more in the
/// same step. The same goes for somebody who stays out, if more would count of what they did." Here,
/// B and H have both removed the stolen X, and only H has said that nothing counts that X did since
/// the theft. Then the person removes H. X stays out because of B. But without the second part, what
/// the thief wrote would count again, and nobody would be asked.
#[test]
fn nothing_more_counts_of_somebody_who_stays_out() {
    let mut story = Story::with(&["B", "H", "X"]);
    let bad_text = story.saves("X");
    story.hears_everything("B");
    let everything = story.without_choice("B", "B", "X");
    story.removes_until("B", "B", "X", everything);
    story.removes("H", "X");
    story.check("A B H K0", "");
    assert!(!story.brain().counting().contains(bad_text));

    let once_more = removes_as_the_program(&mut story, "A", "H");
    story.check("A B K0", "");
    assert!(story.brain().counting().contains(bad_text));
    assert_eq!(once_more, [(story.signer("X"), Set::EMPTY)]);
    story.removes_until("A", "A", "X", Set::EMPTY);
    story.check("A B K0", "");
    assert!(!story.brain().counting().contains(bad_text));
}

/// The paper with the kit K0 was stolen, so A has made K1. Then A is stolen, too, and the person
/// removes it from before that. Now K1 is worth nothing, and K0 gets all new vault keys. A removal
/// can't name a kit. And if the thief had made K1, this would be just right. So the app tells the
/// person that the old kit is valid again, and advises them to make a new one.
#[test]
fn an_old_kit_comes_back_with_the_removal_of_its_successor() {
    let mut story = Story::new();
    story.makes_kit("A", "K1");
    story.check("A H K1 X", "");
    assert_eq!(removes_as_the_program(&mut story, "H", "A"), []);
    story.check("H K0 X", "");
}

/// X deletes a pack if it has all that is in it, and if the key of the pack does not count any more.
/// Before that, it has sent the same with its own key. But that does not help anybody who does not
/// get this key.
///
/// Here the person says on X that A was in wrong hands, and that B is gone. That was wrong, and they
/// say so on B, with the kit. B could read all files before. Now only X, H and the kit have the key
/// for a text that H had saved, and H never comes back to send it again. But B "also keeps all vault
/// keys that the kit opens".
#[test]
fn the_winner_of_a_quarrel_can_read_what_the_kit_can_read() -> Check {
    let mut office = Office::new();
    let [a, h, x, v, b] = [0, 1, 2, 3, 4];
    for _ in [h, x, v, b] {
        office.invite(a)?;
    }
    let before = office.store(a).now();
    sleep(Duration::from_millis(5));
    // This makes a new vault key.
    remove(&mut office, a, v)?;
    for computer in [a, b, h] {
        office.sync(computer)?;
    }
    office.save(h);
    office.sync(h)?;
    let has_text = |office: &Office| !office.computers[b].texts().is_empty();
    let packs = office.storage.memory.names("packs/");
    let could_read = office
        .library
        .read(&packs, &office.keys_for(&Reader::Computer(b)));

    office.sync(x)?;
    let id = |office: &Office, computer: usize| office.store(computer).me().clone();
    let id_of_a = id(&office, a);
    assert!(office.shut_out(x, None, id_of_a.clone(), Some(before), &BTreeSet::new())?);
    remove(&mut office, x, b)?;
    office.sync(x)?;
    office.broken.extend([a, h]);

    office.sync(b)?;
    assert!(!office.is_in(b));
    let within_reach = |office: &Office| {
        let keys = office.keys_for(&Reader::Computer(b));
        office.within_reach(&Reader::Computer(b), &keys)
    };
    assert_eq!(could_read.difference(&within_reach(&office)).count(), 1);
    let kit = office.kits[0].clone();
    let id_of_x = id(&office, x);
    let is_back = BTreeSet::from([id_of_a]);
    assert!(office.shut_out(b, Some(&kit), id_of_x, Some(before), &is_back)?);
    let report = office.sync(b)?;
    assert!(office.is_in(b) && has_text(&office));
    assert_eq!(report.missing_contents, 0);
    assert_eq!(could_read.difference(&within_reach(&office)).count(), 0);
    Ok(())
}

fn remove(office: &mut Office, by: usize, other: usize) -> Check {
    let other = office.store(other).me().clone();
    let store = &mut office.computers[by].opened.store;
    remove_computer(store, &other).map_err(|e| e.to_string())
}
