//! Two computers have shut out each other, and one of them could be stolen. The person decides on a
//! third one. Until then, nothing comes back to the agents that was taken away from them, and
//! afterwards nobody is in again whom the person has not named.

mod common;

use std::collections::BTreeSet;

use common::{Computer, Memory};
use mytopus_core::body::Body;
use mytopus_core::ids::{DeviceId, ItemId};
use mytopus_core::items::{Draft, Who};
use mytopus_core::op::{Action, Heads, Kind};
use mytopus_core::setup::remove_computer;
use mytopus_core::spaces::{PERSONAL, SpaceDraft};

/// The laptop is the stolen one.
struct Three {
    remote: Memory,
    desk: Computer,
    laptop: Computer,
    mini: Computer,
}

fn three() -> Three {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.sync(&remote);
    let mut laptop = desk.invite(&remote, "Laptop");
    let mini = desk.invite(&remote, "Mini");
    laptop.sync(&remote);
    Three {
        remote,
        desk,
        laptop,
        mini,
    }
}

fn id_of(computer: &Computer) -> DeviceId {
    computer.opened.store.me().clone()
}

fn agent(id: &str) -> Who {
    Who::Agent {
        id: id.into(),
        session: String::new(),
    }
}

/// All texts that an agent gets on this computer.
fn texts(computer: &Computer, id: &str) -> Vec<String> {
    let views = computer.opened.store.views(&agent(id));
    let mut texts: Vec<String> = views.iter().map(|v| v.body.text.clone()).collect();
    texts.sort();
    texts
}

fn text(computer: &Computer, item: &ItemId) -> Option<String> {
    let view = computer.opened.store.view(&Who::Person, item);
    view.map(|view| Body::clone(&view.body).text)
}

impl Three {
    /// Everybody hears of everything but the laptop, which is not connected.
    fn sync(&mut self) {
        for _ in 0..2 {
            self.desk.sync(&self.remote);
            self.mini.sync(&self.remote);
        }
    }

    /// The laptop shuts out the desk, as if it had not seen anything of it after `last`.
    fn strike_back(&mut self, last: Heads) {
        let device = id_of(&self.desk);
        let store = &mut self.laptop.opened.store;
        store
            .write(|w| w.add(Action::DeviceRemove { device, last }))
            .unwrap();
        self.laptop.sync(&self.remote);
        self.sync();
        let membership = &self.mini.opened.store.state().membership;
        for computer in [&self.desk, &self.laptop] {
            assert!(membership.is_contested(&id_of(computer)));
        }
    }

    /// The person decides on the third computer: one goes, and the other is still theirs.
    fn decide(&mut self, gone: &DeviceId, back: &DeviceId) {
        let store = &mut self.mini.opened.store;
        let me = store.me().clone();
        let last = store.last_to_count(gone, None, &[back, &me]);
        let first = Action::DeviceRemove {
            device: gone.clone(),
            last,
        };
        let all = store.removals(&me, first, &BTreeSet::from([back.clone()]));
        store
            .write(|w| all.into_iter().try_for_each(|a| w.add(a).map(drop)))
            .unwrap();
        self.sync();
    }
}

#[test]
fn what_was_deleted_stays_away_from_agents() {
    for is_desk_right in [true, false] {
        let mut three = three();
        let laptop = &mut three.laptop;
        let old = laptop.save("Old");
        let new = laptop.save("Before");
        let common = laptop.save("Common");
        let rule = Draft::new(Kind::Instruction, PERSONAL, "Bait", "Bait");
        let bait = laptop.opened.store.save(&Who::Person, rule).unwrap().id;
        laptop.sync(&three.remote);
        three.sync();
        assert_eq!(
            texts(&three.mini, "one"),
            ["Bait", "Before", "Common", "Old"]
        );
        let last = three.desk.opened.store.heads();
        let last = last[&id_of(&three.desk)].clone();

        // The person cleans up on the desk before they shut out the laptop. One of the entries is
        // changed once more on the third computer.
        let gone = [bait.clone(), old.clone()];
        three.desk.opened.store.delete(&Who::Person, &gone).unwrap();
        three.desk.edit(&new, "After");
        three.desk.edit(&common, "Common, by the desk");
        three.sync();
        three.mini.edit(&common, "Common, by the mini");
        three.sync();
        remove_computer(&mut three.desk.opened.store, &id_of(&three.laptop)).unwrap();
        three.sync();
        let cleaned = ["After", "Common, by the mini"];
        assert_eq!(texts(&three.mini, "one"), cleaned);

        three.strike_back(last);
        assert_eq!(texts(&three.mini, "one"), ["Common, by the mini"]);
        // The person sees how it is.
        assert_eq!(text(&three.mini, &bait).unwrap(), "Bait");
        assert_eq!(text(&three.mini, &new).unwrap(), "Before");
        assert!(texts(&three.desk, "one").len() <= 1);

        let [desk, laptop] = [&three.desk, &three.laptop].map(id_of);
        if is_desk_right {
            three.decide(&laptop, &desk);
            assert_eq!(texts(&three.mini, "one"), cleaned);
            assert_eq!(texts(&three.desk, "one"), cleaned);
        } else {
            three.decide(&desk, &laptop);
            let mut all = texts(&three.mini, "one");
            all.retain(|text| !text.starts_with("Common"));
            assert_eq!(all, ["Bait", "Before", "Old"]);
        }
    }
}

/// The settings of an area don't count any more, but what they forbid stays forbidden.
#[test]
fn rights_that_were_taken_away_stay_away() {
    let mut three = three();
    let last = three.desk.opened.store.heads();
    let last = last[&id_of(&three.desk)].clone();
    let personal = SpaceDraft {
        id: Some(PERSONAL.into()),
        title: "Personal".into(),
        all_agents: Some(false),
        agents: Some(BTreeSet::from(["one".into()])),
        ..SpaceDraft::default()
    };
    let store = &mut three.desk.opened.store;
    store.save_space(&Who::Person, personal).unwrap();
    three.sync();
    three.mini.save("Private");
    three.sync();
    remove_computer(&mut three.desk.opened.store, &id_of(&three.laptop)).unwrap();
    three.sync();
    let who_sees_it = |three: &Three| ["one", "two"].map(|id| texts(&three.mini, id).len());
    assert_eq!(who_sees_it(&three), [1, 0]);
    three.strike_back(last);
    assert_eq!(who_sees_it(&three), [1, 0]);
    let [desk, laptop] = [&three.desk, &three.laptop].map(id_of);
    three.decide(&laptop, &desk);
    assert_eq!(who_sees_it(&three), [1, 0]);
}

/// The desk has removed one computer by mistake and later a stolen one. Then it breaks. If the
/// person takes back the mistake, the stolen one stays out.
#[test]
fn nobody_comes_back_without_being_named() {
    let mut three = three();
    let old = three.desk.invite(&three.remote, "Old");
    three.sync();
    let mistake = id_of(&three.laptop);
    for id in [&mistake, &id_of(&old)] {
        remove_computer(&mut three.desk.opened.store, id).unwrap();
    }
    three.sync();
    assert_eq!(three.mini.names(), ["Desk", "Mini"]);
    three.decide(&id_of(&three.desk), &mistake);
    assert_eq!(three.mini.names(), ["Laptop", "Mini"]);
    three.laptop.sync(&three.remote);
    assert_eq!(three.laptop.names(), ["Laptop", "Mini"]);
}
