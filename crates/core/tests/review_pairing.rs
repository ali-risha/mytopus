//! Adding a computer while somebody else is watching. Each test says what should happen, so each one
//! fails as long as the problem is there.

mod common;

use common::{Computer, Memory};
use mytopus_core::keychain::in_file;
use mytopus_core::pairing::{Invitation, Joining, Step};

/// The storage does not know the code, but it can copy one message over another one.
#[test]
fn the_storage_cannot_say_no_in_the_name_of_the_person() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let invitation = Invitation::new(&remote).unwrap();
    let offer = remote.names("pair/")[0].clone();
    let mut files = remote.files.lock().unwrap();
    let data = files[&offer].clone();
    files.insert(offer.replace("-offer", "-answer"), data);
    drop(files);
    let dir = tempfile::tempdir().unwrap();
    let mut joining = Joining::new(invitation.code().clone(), "Laptop");
    let step = joining.step(dir.path(), &*in_file(dir.path()), &remote);
    assert!(matches!(step.unwrap(), Step::Waiting));
}

/// Somebody saw the code on the screen, can write to the storage, and is faster. The person sees
/// the name that they expect and says yes.
#[test]
fn a_computer_that_somebody_else_was_faster_than_is_told_so() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let invitation = Invitation::new(&remote).unwrap();
    let homes = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let [mut thief, mut laptop] =
        ["Laptop", "Laptop"].map(|name| Joining::new(invitation.code().clone(), name));
    let step = |joining: &mut Joining, home: &tempfile::TempDir| {
        let keychain = in_file(home.path());
        joining.step(home.path(), &*keychain, &remote)
    };
    assert!(matches!(step(&mut thief, &homes[0]), Ok(Step::Waiting)));
    assert!(matches!(step(&mut laptop, &homes[1]), Ok(Step::Waiting)));
    let request = invitation.request(&remote).unwrap().unwrap();
    assert_eq!(request.name, "Laptop");
    let opened = &mut a.opened;
    invitation
        .accept(&mut opened.store, &mut opened.ring, &remote, &request)
        .unwrap();
    // The computer of the person has the answer, and could see that it is not meant for it.
    let told = !matches!(step(&mut laptop, &homes[1]), Ok(Step::Waiting));
    let is_in = matches!(step(&mut thief, &homes[0]), Ok(Step::Done(_)));
    assert_eq!((is_in, told), (true, true));
}
