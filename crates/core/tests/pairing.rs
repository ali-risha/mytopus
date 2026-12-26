//! Adding a computer, also while somebody who has seen the code tries to get in.
//!
//! This somebody can do everything that is possible with the code and with the storage: read,
//! change and replace all messages.

mod common;

use std::collections::BTreeSet;

use common::{Computer, Memory};
use mytopus_core::ids::{KeyId, hex};
use mytopus_core::keychain::{Keychain, in_file};
use mytopus_core::keys::{PairCode, SecretKey, VaultKey};
use mytopus_core::op::SignedGenesis;
use mytopus_core::pairing::{Invitation, Joining, Step};
use mytopus_core::setup::{Opened, SetupError};
use mytopus_core::store::StoreError;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

/// A computer that is about to join.
struct Newcomer {
    joining: Joining,
    keychain: Box<dyn Keychain>,
    dir: TempDir,
}

impl Newcomer {
    fn new(code: &PairCode, name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self {
            joining: Joining::new(code.clone(), name),
            keychain: in_file(dir.path()),
            dir,
        }
    }

    fn step(&mut self, remote: &Memory) -> Step {
        let step = self
            .joining
            .step(self.dir.path(), &*self.keychain, remote)
            .unwrap();
        assert!(
            matches!(step, Step::Done(_)) || !self.dir.path().join("vault").exists(),
            "nothing is left of a try"
        );
        step
    }
}

fn first() -> (Computer, Memory) {
    let remote = Memory::default();
    let (mut desk, _) = Computer::first("Desk");
    desk.save("one");
    desk.sync(&remote);
    (desk, remote)
}

fn invite(desk: &Computer, remote: &Memory) -> Invitation {
    Invitation::new(remote, desk.opened.store.key().clone()).unwrap()
}

fn try_accept(
    desk: &mut Computer,
    invitation: &Invitation,
    remote: &Memory,
) -> Result<(), SetupError> {
    let Opened { store, ring } = &mut desk.opened;
    invitation.accept(store, ring, remote)
}

fn accept(desk: &mut Computer, invitation: &Invitation, remote: &Memory) {
    try_accept(desk, invitation, remote).unwrap();
}

/// A computer that has asked, and both show the same number.
fn asking(desk: &Computer, remote: &Memory) -> (Invitation, Newcomer) {
    let mut invitation = invite(desk, remote);
    let mut laptop = Newcomer::new(invitation.code(), "Laptop");
    assert!(matches!(laptop.step(remote), Step::Waiting));
    let number = invitation.guest(remote).unwrap().unwrap().number();
    assert!(matches!(laptop.step(remote), Step::Compare));
    assert!(laptop.joining.say_yes(&number));
    (invitation, laptop)
}

/// The vault keys in the storage that somebody can open.
fn keys_of(remote: &Memory, key: &SecretKey) -> BTreeSet<KeyId> {
    let files = remote.files.lock().unwrap();
    let wrapped = files.iter().filter(|(name, _)| name.starts_with("keys/"));
    wrapped
        .filter_map(|(_, data)| Some(VaultKey::unwrap(key, data).ok()?.id().clone()))
        .collect()
}

fn name(code: &PairCode, what: &str) -> String {
    format!("pair/{}-{what}.age", code.meeting_id())
}

fn is_there(remote: &Memory, code: &PairCode, what: &str) -> bool {
    remote.names("pair/").contains(&name(code, what))
}

/// The text of a message.
fn read(remote: &Memory, code: &PairCode, what: &str) -> Vec<u8> {
    let files = remote.files.lock().unwrap();
    let text = code.open(&files[&name(code, what)], 1 << 20).unwrap();
    text.to_vec()
}

/// Writes a message, also over another one.
fn forge(remote: &Memory, code: &PairCode, what: &str, content: Value) {
    let text = json!({"what": what, "content": content}).to_string();
    let data = code.seal(text.as_bytes()).unwrap();
    remote.files.lock().unwrap().insert(name(code, what), data);
}

/// Written out once more by hand, so that a change of the real one does not go unnoticed.
fn hash(purpose: &str, parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    hash.update((purpose.len() as u64).to_be_bytes());
    hash.update(purpose);
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hex(&hash.finalize())
}

/// After that time, nobody can do anything with a code any more, however far they got with it.
#[test]
fn a_code_ends_after_a_while() {
    let (mut desk, remote) = first();
    let is_over = |laptop: &mut Newcomer| matches!(laptop.step(&remote), Step::Expired);
    let end = |mut laptop: Newcomer| {
        laptop.joining = laptop.joining.valid_for(-1);
        laptop
    };
    // Nobody has shown this code.
    let nobody = Newcomer::new(&PairCode::generate(), "Laptop");
    assert!(is_over(&mut end(nobody)));
    // The old computer never looked.
    let mut invitation = invite(&desk, &remote);
    let mut early = Newcomer::new(invitation.code(), "Laptop");
    assert!(matches!(early.step(&remote), Step::Waiting));
    assert!(is_over(&mut end(early)));
    assert!(!invitation.is_over());
    invitation = invitation.valid_for(-1);
    assert!(invitation.is_over());
    // Both show their number, and nobody said yes on the old one.
    let (_, laptop) = asking(&desk, &remote);
    assert!(is_over(&mut end(laptop)));
    // An answer that is there already counts all the same, because that computer is in.
    let (invitation, laptop) = asking(&desk, &remote);
    accept(&mut desk, &invitation, &remote);
    assert!(matches!(end(laptop).step(&remote), Step::Done(_)));
}

#[test]
fn both_computers_show_the_same_number() {
    let (mut desk, remote) = first();
    let mut invitation = invite(&desk, &remote);
    let code = invitation.code().clone();
    let mut laptop = Newcomer::new(&code, "Laptop");
    assert!(matches!(laptop.step(&remote), Step::Waiting));
    assert_eq!(laptop.joining.number(), None);
    // Nobody may know the random value before the old computer has settled on a request.
    assert!(!is_there(&remote, &code, "reveal"));
    let guest = invitation.guest(&remote).unwrap().unwrap().clone();
    assert!(is_there(&remote, &code, "reveal"));
    assert!(matches!(laptop.step(&remote), Step::Compare));
    let number = guest.number();
    assert_eq!(laptop.joining.number().unwrap(), number);
    let (start, end) = number.split_once(' ').unwrap();
    for half in [start, end] {
        assert_eq!(half.len(), 3, "{number}");
        assert!(half.chars().all(|digit| digit.is_ascii_digit()), "{number}");
    }

    // A yes on one side is not enough.
    accept(&mut desk, &invitation, &remote);
    assert!(matches!(laptop.step(&remote), Step::Compare));
    let other = if number == "000 000" {
        "000 001"
    } else {
        "000 000"
    };
    assert!(!laptop.joining.say_yes(other));
    assert!(matches!(laptop.step(&remote), Step::Compare));
    assert!(laptop.joining.say_yes(&number));
    let Step::Done(opened) = laptop.step(&remote) else {
        panic!("the laptop did not get in");
    };
    assert_eq!(*opened.store.me(), guest.id());
    assert_eq!(desk.names(), ["Desk", "Laptop"]);
    // The old one can see that it is over.
    assert!(invitation.is_open(&remote).unwrap());
    laptop.joining.clean_up(&remote);
    assert!(!invitation.is_open(&remote).unwrap());
    assert!(remote.names("pair/").is_empty());
}

#[test]
fn another_pair_has_another_number() {
    let (desk, remote) = first();
    let mut numbers = std::collections::BTreeSet::new();
    for _ in 0..20 {
        let mut invitation = invite(&desk, &remote);
        let mut laptop = Newcomer::new(invitation.code(), "Laptop");
        laptop.step(&remote);
        numbers.insert(invitation.guest(&remote).unwrap().unwrap().number());
    }
    // Two equal ones in 20 would be possible, but they are as rare as a big win in a lottery.
    assert!(numbers.len() >= 19, "{numbers:?}");
}

#[test]
fn whoever_is_faster_with_the_code_does_not_get_in_unseen() {
    let (mut desk, remote) = first();
    let mut invitation = invite(&desk, &remote);
    let code = invitation.code().clone();
    let mut thief = Newcomer::new(&code, "Laptop");
    let mut laptop = Newcomer::new(&code, "Laptop");
    assert!(matches!(thief.step(&remote), Step::Waiting));
    assert!(matches!(laptop.step(&remote), Step::Waiting));
    let shown = invitation.guest(&remote).unwrap().unwrap().number();
    // The person sees a number on the desk, but none on the laptop.
    assert!(matches!(laptop.step(&remote), Step::Refused));
    assert_eq!(laptop.joining.number(), None);
    assert!(matches!(thief.step(&remote), Step::Compare));
    assert_eq!(thief.joining.number().unwrap(), shown);
    invitation.refusal().unwrap().tell(&remote).unwrap();
    assert!(thief.joining.say_yes(&shown));
    assert!(matches!(thief.step(&remote), Step::Refused));
    desk.sync(&remote);
    assert_eq!(desk.names(), ["Desk"]);
}

#[test]
fn the_old_computer_settles_on_the_first_request() {
    let (desk, remote) = first();
    let mut invitation = invite(&desk, &remote);
    let code = invitation.code().clone();
    let mut laptop = Newcomer::new(&code, "Laptop");
    laptop.step(&remote);
    let guest = invitation.guest(&remote).unwrap().unwrap().clone();
    let key = SecretKey::generate().public();
    forge(
        &remote,
        &code,
        "request",
        json!({"key": key, "name": "Laptop"}),
    );
    assert_eq!(*invitation.guest(&remote).unwrap().unwrap(), guest);
    assert!(matches!(laptop.step(&remote), Step::Compare));
}

/// Somebody stands between the two computers and talks to each of them in the name of the other.
/// For that, the two see different files in the storage.
#[test]
fn somebody_in_between_can_not_make_the_numbers_match() {
    let (desk, towards_desk) = first();
    let towards_laptop = Memory::default();
    let mut invitation = invite(&desk, &towards_desk);
    let code = invitation.code().clone();

    let key = SecretKey::generate();
    let random = [7; 32];
    let hidden = hash("mytopus/pair-hidden/v1", &[&random]);
    let offer = json!({"mytopus": 1, "key": key.public(), "hidden": hidden});
    forge(&towards_laptop, &code, "offer", offer);
    let mut laptop = Newcomer::new(&code, "Laptop");
    assert!(matches!(laptop.step(&towards_laptop), Step::Waiting));
    let request = read(&towards_laptop, &code, "request");
    let request = hash("mytopus/pair-request/v1", &[&request]);

    // Another random value than the one that was promised does not count, so there is no second
    // guess.
    let other = json!({"random": hex(&[8; 32]), "request": request});
    forge(&towards_laptop, &code, "reveal", other);
    assert!(matches!(laptop.step(&towards_laptop), Step::Waiting));
    let reveal = json!({"random": hex(&random), "request": request});
    forge(&towards_laptop, &code, "reveal", reveal);
    assert!(matches!(laptop.step(&towards_laptop), Step::Compare));

    let mut spy = Newcomer::new(&code, "Laptop");
    spy.step(&towards_desk);
    let on_desk = invitation.guest(&towards_desk).unwrap().unwrap().number();
    assert_ne!(laptop.joining.number().unwrap(), on_desk);
}

/// All messages are real until both sides show the same number. Only the answer is not.
#[test]
fn nobody_else_can_answer() {
    let (mut desk, remote) = first();
    let (stranger, _) = first();
    let mut invitation = invite(&desk, &remote);
    let code = invitation.code().clone();
    let mut laptop = Newcomer::new(&code, "Laptop");
    laptop.step(&remote);
    let number = invitation.guest(&remote).unwrap().unwrap().number();
    laptop.step(&remote);
    assert!(laptop.joining.say_yes(&number));

    let answer =
        |genesis: Option<&SignedGenesis>| json!({"genesis": genesis, "known": {}}).to_string();
    let other_brain = answer(Some(stranger.opened.store.signed_genesis()));
    let no = answer(None);
    for text in [&other_brain, &no] {
        for signature in [
            stranger.opened.store.key().sign(text.as_bytes()),
            // Even the right key does not help if it was signed for something else.
            desk.opened.store.key().sign(text.as_bytes()),
            String::new(),
        ] {
            let signed = json!({"answer": text, "signature": signature});
            forge(&remote, &code, "answer", signed);
            assert!(matches!(laptop.step(&remote), Step::Waiting));
        }
    }

    // An answer from another talk of the same two computers does not count either.
    let mut earlier = invite(&desk, &remote);
    let earlier_code = earlier.code().clone();
    let mut tablet = Newcomer::new(&earlier_code, "Tablet");
    tablet.step(&remote);
    earlier.guest(&remote).unwrap().unwrap();
    earlier.refusal().unwrap().tell(&remote).unwrap();
    let old = read(&remote, &earlier_code, "answer");
    let old = serde_json::from_slice::<Value>(&old).unwrap();
    forge(&remote, &code, "answer", old["content"].clone());
    assert!(matches!(laptop.step(&remote), Step::Waiting));

    remote.files.lock().unwrap().remove(&name(&code, "answer"));
    accept(&mut desk, &invitation, &remote);
    assert!(matches!(laptop.step(&remote), Step::Done(_)));
}

/// The storage does not know the code, but it can copy files.
#[test]
fn a_copied_message_is_not_another_one() {
    let (mut desk, remote) = first();
    let mut invitation = invite(&desk, &remote);
    let code = invitation.code().clone();
    let copy = |from: &str, to: &str| {
        let mut files = remote.files.lock().unwrap();
        let data = files[&name(&code, from)].clone();
        files.insert(name(&code, to), data);
    };
    let remove = |what: &str| {
        remote.files.lock().unwrap().remove(&name(&code, what));
    };
    copy("offer", "request");
    assert!(invitation.guest(&remote).unwrap().is_none());
    remove("request");
    let mut laptop = Newcomer::new(&code, "Laptop");
    laptop.step(&remote);
    for (from, to) in [
        ("offer", "reveal"),
        ("request", "reveal"),
        ("offer", "stop"),
    ] {
        copy(from, to);
        assert!(matches!(laptop.step(&remote), Step::Waiting));
        assert!(!invitation.is_stopped(&remote).unwrap());
        remove(to);
    }
    let number = invitation.guest(&remote).unwrap().unwrap().number();
    laptop.step(&remote);
    assert!(laptop.joining.say_yes(&number));
    for from in ["offer", "request", "reveal"] {
        copy(from, "answer");
        assert!(matches!(laptop.step(&remote), Step::Waiting));
        remove("answer");
    }
    accept(&mut desk, &invitation, &remote);
    assert!(matches!(laptop.step(&remote), Step::Done(_)));
}

#[test]
fn a_no_on_the_new_computer_reaches_the_old_one() {
    let (desk, remote) = first();
    let mut invitation = invite(&desk, &remote);
    let mut laptop = Newcomer::new(invitation.code(), "Laptop");
    laptop.step(&remote);
    invitation.guest(&remote).unwrap().unwrap();
    assert!(!invitation.is_stopped(&remote).unwrap());
    laptop.joining.stop().tell(&remote).unwrap();
    assert!(invitation.is_stopped(&remote).unwrap());
    invitation.clean_up(&remote);
    assert!(remote.names("pair/").is_empty());
}

/// The person says yes, but the network fails at some point. Then they compare the numbers once
/// more and say no. Whoever runs the storage can see to it that it fails.
#[test]
fn a_no_counts_no_matter_where_a_yes_has_failed() {
    let mut has_shared = false;
    for calls in 1.. {
        let (mut desk, remote) = first();
        let mut invitation = invite(&desk, &remote);
        let code = invitation.code().clone();
        let thief = SecretKey::generate();
        let request = json!({"key": thief.public(), "name": "Laptop"});
        forge(&remote, &code, "request", request);
        assert!(invitation.refusal().is_none());
        invitation.guest(&remote).unwrap().unwrap();
        let refusal = invitation.refusal().unwrap().clone();

        remote.fail_after(calls);
        let result = try_accept(&mut desk, &invitation, &remote);
        remote.fail_after(0);
        // Whoever looks at the storage all the time has seen this.
        let seen = keys_of(&remote, &thief);
        let was_in = refusal.shut_out(&mut desk.opened.store).unwrap();
        assert!(was_in || seen.is_empty(), "nobody said that it was in");
        has_shared |= !seen.is_empty();
        refusal.tell(&remote).unwrap();
        invitation.clean_up(&remote);

        // The program does this in the background.
        desk.save("two");
        desk.sync(&remote);
        assert_eq!(desk.names(), ["Desk"], "failed at call {calls}");
        assert_eq!(keys_of(&remote, &thief), BTreeSet::new(), "{calls}");
        let membership = &desk.opened.store.state().membership;
        let newest = desk.opened.ring.current(membership).unwrap().id();
        assert!(!seen.contains(newest), "failed at call {calls}");
        assert!(!refusal.shut_out(&mut desk.opened.store).unwrap() || was_in);

        // There is no way back.
        let again = try_accept(&mut desk, &invitation, &remote);
        assert!(matches!(again, Err(SetupError::NotLetIn)), "{again:?}");
        assert_eq!(desk.names(), ["Desk"]);
        if result.is_ok() {
            assert!(calls > 10, "it needs more calls than {calls}");
            break;
        }
    }
    assert!(has_shared, "no try got as far as the keys");
}

#[test]
fn a_yes_can_be_said_again_after_it_has_failed() {
    for calls in 1.. {
        let (mut desk, remote) = first();
        let (invitation, mut laptop) = asking(&desk, &remote);
        remote.fail_after(calls);
        let is_done = try_accept(&mut desk, &invitation, &remote).is_ok();
        remote.fail_after(0);
        accept(&mut desk, &invitation, &remote);
        assert!(matches!(laptop.step(&remote), Step::Done(_)), "{calls}");
        assert_eq!(desk.names(), ["Desk", "Laptop"], "failed at call {calls}");
        if is_done {
            break;
        }
    }
}

/// The new computer has read the yes already, but it is not finished.
#[test]
fn a_no_right_after_a_yes_reaches_the_new_computer() {
    for is_told in [true, false] {
        let (mut desk, remote) = first();
        let (invitation, mut laptop) = asking(&desk, &remote);
        accept(&mut desk, &invitation, &remote);
        let yes = read(&remote, invitation.code(), "answer");

        let refusal = invitation.refusal().unwrap();
        assert!(refusal.shut_out(&mut desk.opened.store).unwrap());
        assert!(refusal.is_said());
        desk.sync(&remote);
        refusal.tell(&remote).unwrap();
        assert_ne!(read(&remote, invitation.code(), "answer"), yes);
        if !is_told {
            // Without the word it notices it by itself, as soon as it gets something to read.
            let yes = serde_json::from_slice::<Value>(&yes).unwrap();
            let content = yes["content"].clone();
            forge(&remote, invitation.code(), "answer", content);
            assert!(matches!(laptop.step(&remote), Step::Waiting));
            continue;
        }
        assert!(matches!(laptop.step(&remote), Step::Refused));
    }
}

/// The new computer was let in and shut out again while its keys were still in the storage.
#[test]
fn a_computer_that_is_already_shut_out_does_not_wait() {
    let (mut desk, remote) = first();
    let (invitation, mut laptop) = asking(&desk, &remote);
    accept(&mut desk, &invitation, &remote);
    let keys = remote.files.lock().unwrap().clone();
    let refusal = invitation.refusal().unwrap();
    assert!(refusal.shut_out(&mut desk.opened.store).unwrap());
    desk.sync(&remote);
    let keys = keys.into_iter().filter(|(name, _)| name.contains("keys/"));
    remote.files.lock().unwrap().extend(keys);
    assert!(matches!(laptop.step(&remote), Step::Refused));
}

/// Another computer has removed the new one before the answer was there.
#[test]
fn a_removed_computer_is_not_let_in_by_the_same_yes() {
    let (mut desk, remote) = first();
    let mut tablet = desk.invite(&remote, "Tablet");
    let (invitation, _laptop) = asking(&desk, &remote);
    accept(&mut desk, &invitation, &remote);
    tablet.sync(&remote);
    let id = invitation.refusal().unwrap().guest();
    mytopus_core::setup::remove_computer(&mut tablet.opened.store, id).unwrap();
    tablet.sync(&remote);
    let again = try_accept(&mut desk, &invitation, &remote);
    assert!(matches!(again, Err(SetupError::NotLetIn)), "{again:?}");
    assert_eq!(desk.names(), ["Desk", "Tablet"]);
}

/// The files of a computer were copied. Everything counts that the copy does.
#[test]
fn a_copied_computer_can_let_somebody_in() {
    let (mut desk, remote) = first();
    let mut copy = desk.copied();
    desk.save("two");
    desk.sync(&remote);
    copy.save("three");
    let (invitation, mut laptop) = asking(&copy, &remote);
    accept(&mut copy, &invitation, &remote);
    let Step::Done(opened) = laptop.step(&remote) else {
        panic!("the new computer did not get in");
    };
    assert_eq!(opened.store.state().items.len(), 3);
    desk.sync(&remote);
    assert_eq!(desk.names(), ["Desk", "Laptop"]);
}

/// The others don't listen to it, so nobody could be shut out again either.
#[test]
fn a_computer_that_is_out_lets_nobody_in() {
    let (mut desk, remote) = first();
    let mut tablet = desk.invite(&remote, "Tablet");
    let (invitation, _laptop) = asking(&tablet, &remote);
    let id = tablet.opened.store.me().clone();
    mytopus_core::setup::remove_computer(&mut desk.opened.store, &id).unwrap();
    desk.sync(&remote);
    let result = try_accept(&mut tablet, &invitation, &remote);
    let removed = SetupError::Store(StoreError::Removed);
    assert_eq!(
        format!("{result:?}"),
        format!("{:?}", Err::<(), _>(removed))
    );
    desk.sync(&remote);
    assert_eq!(desk.names(), ["Desk"]);
}
