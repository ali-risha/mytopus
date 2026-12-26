//! Adding a computer, also while somebody who has seen the code tries to get in.
//!
//! This somebody can do everything that is possible with the code and with the storage: read,
//! change and replace all messages.

mod common;

use common::{Computer, Memory};
use mytopus_core::ids::hex;
use mytopus_core::keychain::{Keychain, in_file};
use mytopus_core::keys::{PairCode, SecretKey};
use mytopus_core::op::SignedGenesis;
use mytopus_core::pairing::{Invitation, Joining, Step};
use mytopus_core::setup::Opened;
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

fn accept(desk: &mut Computer, invitation: &Invitation, remote: &Memory) {
    let Opened { store, ring } = &mut desk.opened;
    invitation.accept(store, ring, remote).unwrap();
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
    invitation.refuse(&remote).unwrap();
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
        |genesis: Option<&SignedGenesis>| json!({"genesis": genesis, "limits": {}}).to_string();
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
    earlier.refuse(&remote).unwrap();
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
    laptop.joining.stop(&remote).unwrap();
    assert!(invitation.is_stopped(&remote).unwrap());
    invitation.clean_up(&remote);
    assert!(remote.names("pair/").is_empty());
}
