//! Errors of the disk at the worst moment. The test says what should happen, so it fails as long as
//! the problem is there.

mod common;

use std::fs;

use common::{Computer, Memory};
use mytopus_core::setup;

/// Changes of two other computers arrive together. The first file can be written, the second one
/// can't, because the disk is full or another program has it open. A moment later all is fine.
#[test]
fn an_error_while_writing_does_no_lasting_damage() {
    let remote = Memory::default();
    let (mut a, _) = Computer::first("A");
    a.sync(&remote);
    let mut b = a.invite(&remote, "B");
    let mut c = a.invite(&remote, "C");
    b.save("b1");
    b.sync(&remote);
    c.save("c1");
    c.sync(&remote);
    a.sync(&remote);
    b.save("b2");
    b.sync(&remote);
    c.save("c2");
    c.sync(&remote);

    let last = b.opened.store.me().max(c.opened.store.me());
    let file = format!("vault/ops/{last}.jsonl");
    let file = a.dir.path().join(file);
    let normal = fs::metadata(&file).unwrap().permissions();
    let mut locked = normal.clone();
    locked.set_readonly(true);
    fs::set_permissions(&file, locked).unwrap();
    assert!(a.try_sync(&remote).is_err());
    fs::set_permissions(&file, normal).unwrap();
    a.sync(&remote);
    assert_eq!(a.texts().len(), 4);

    let again = setup::open(a.dir.path(), &*a.keychain);
    let again = again.map(|o| o.store.heights()).map_err(|e| e.to_string());
    assert_eq!(again, Ok(a.opened.store.heights()));
}
