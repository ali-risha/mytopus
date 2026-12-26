//! What every kind of place has to do in the same way. Each kind runs all of this.

use std::fs;
use std::path::Path;
use std::sync::Barrier;
use std::thread;

use mytopus_core::remote::{MAX_NAME, Remote, RemoteError, RemoteFile};

/// Opens the same place again, like another computer would.
pub type Open<'a> = &'a dyn Fn() -> Box<dyn Remote>;

/// Two threads of one program never replace each other's file. Whether that also holds for two
/// computers at the very same moment depends on the server.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Race {
    OneProgram,
    TwoComputers,
}

/// Run the whole suite. The place must be empty, and is empty again afterwards.
pub fn run(open: Open, race: Race) {
    let remote = open();
    assert_eq!(list(&*remote, ""), [], "the place must be empty");
    empty_place(&*remote);
    round_trip(&*remote, &*open());
    nothing_is_replaced(&*remote, &*open());
    names(&*remote);
    bad_names(&*remote);
    prefixes(&*remote);
    size_limit(&*remote);
    big_file(&*remote);
    same_name_at_once(open, race);
    mytopus_storage::check(&*remote).unwrap();
    assert_eq!(list(&*remote, ""), [], "nothing may stay behind");
}

pub fn list(remote: &dyn Remote, prefix: &str) -> Vec<RemoteFile> {
    let mut files = remote.list(prefix).unwrap();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

pub fn file(name: &str, size: usize) -> RemoteFile {
    RemoteFile {
        name: name.into(),
        size: size as u64,
    }
}

/// Data that looks like nothing in particular, and is different for every seed.
pub fn noise(size: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..size)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[1]
        })
        .collect()
}

/// All files that a server really has in its folder on this computer, hidden ones too.
pub fn files_below(path: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_below(&path));
        } else {
            files.push(path.display().to_string());
        }
    }
    files
}

fn delete_all(remote: &dyn Remote) {
    for file in list(remote, "") {
        remote.delete(&file.name).unwrap();
    }
    assert_eq!(list(remote, ""), []);
}

fn empty_place(remote: &dyn Remote) {
    assert_eq!(list(remote, "packs/"), []);
    for name in ["mytopus.json", "packs/1.age"] {
        assert!(matches!(remote.get(name, 100), Err(RemoteError::NotFound(n)) if n == name));
        remote.delete(name).unwrap();
    }
    assert!(!remote.describe().is_empty());
}

fn round_trip(remote: &dyn Remote, other: &dyn Remote) {
    let every_byte: Vec<u8> = (0..=255).collect();
    remote.put_new("packs/1.age", &every_byte).unwrap();
    remote.put_new("mytopus.json", b"{}").unwrap();
    remote.put_new("packs/empty.age", b"").unwrap();
    let expected = [
        file("mytopus.json", 2),
        file("packs/1.age", 256),
        file("packs/empty.age", 0),
    ];
    for remote in [remote, other] {
        assert_eq!(list(remote, ""), expected);
        assert_eq!(remote.get("packs/1.age", 256).unwrap(), every_byte);
        assert_eq!(remote.get("mytopus.json", 1000).unwrap(), b"{}");
        assert_eq!(remote.get("packs/empty.age", 0).unwrap(), b"");
    }
    other.delete("packs/1.age").unwrap();
    assert!(matches!(
        remote.get("packs/1.age", 256),
        Err(RemoteError::NotFound(_))
    ));
    // A deleted name is free again.
    remote.put_new("packs/1.age", b"new").unwrap();
    assert_eq!(other.get("packs/1.age", 3).unwrap(), b"new");
    delete_all(remote);
}

fn nothing_is_replaced(remote: &dyn Remote, other: &dyn Remote) {
    remote.put_new("packs/1.age", b"first").unwrap();
    for remote in [remote, other] {
        for data in [&b"second"[..], b"first", b""] {
            let answer = remote.put_new("packs/1.age", data);
            assert!(
                matches!(&answer, Err(RemoteError::AlreadyExists(n)) if n == "packs/1.age"),
                "{answer:?}"
            );
        }
    }
    assert_eq!(remote.get("packs/1.age", 100).unwrap(), b"first");
    assert_eq!(list(remote, ""), [file("packs/1.age", 5)]);
    delete_all(remote);
}

fn names(remote: &dyn Remote) {
    let longest = format!("packs/{}", "n".repeat(MAX_NAME - 6));
    let names = [
        "0",
        "a-b_c.d--e__f..g",
        "chats/0a1b2c-17.age",
        "deep/er/and/deep.er/1.age",
        "letters-abcdefghijklmnopqrstuvwxyz0123456789",
        &longest,
    ];
    for (n, name) in names.iter().enumerate() {
        remote.put_new(name, name.as_bytes()).unwrap();
        assert_eq!(list(remote, "").len(), n + 1, "{name}");
    }
    for name in names {
        assert_eq!(remote.get(name, 200).unwrap(), name.as_bytes());
        assert_eq!(list(remote, name), [file(name, name.len())]);
    }
    delete_all(remote);
}

fn bad_names(remote: &dyn Remote) {
    let too_long = "n".repeat(MAX_NAME + 1);
    for name in [
        "",
        "/",
        "/etc/passwd",
        "../outside",
        "packs/../../outside",
        "packs//1.age",
        "packs/",
        ".hidden",
        "packs/.hidden",
        "Upper.age",
        "back\\slash",
        "c:stream",
        "with space",
        "per%2e%2ecent",
        "question?mark",
        "quote\"mark",
        "line\nbreak",
        "zero\0byte",
        "zoë",
        &too_long,
    ] {
        let answers = [
            remote.get(name, 10).map(|_| ()),
            remote.put_new(name, b"x"),
            remote.delete(name),
        ];
        for answer in answers {
            assert!(
                matches!(answer, Err(RemoteError::BadName(_))),
                "{name:?}: {answer:?}"
            );
        }
    }
    for prefix in ["/", "../", "packs//", ".git/", "Packs/", "a b"] {
        let answer = remote.list(prefix);
        assert!(
            matches!(answer, Err(RemoteError::BadName(_))),
            "{prefix:?}: {answer:?}"
        );
    }
    assert_eq!(list(remote, ""), []);
}

fn prefixes(remote: &dyn Remote) {
    let names = [
        "mytopus.json",
        "packs/a1.age",
        "packs/a2.age",
        "packs/b1.age",
        "pair/a1.age",
        "packs-old/1.age",
    ];
    for name in names {
        remote.put_new(name, b"x").unwrap();
    }
    for (prefix, count) in [
        ("", 6),
        ("p", 5),
        ("packs", 4),
        ("packs/", 3),
        ("packs/a", 2),
        ("packs/a1.age", 1),
        ("packs/a1.agent", 0),
        ("pair/", 1),
        ("chats/", 0),
        ("mytopus.", 1),
    ] {
        let found = list(remote, prefix);
        assert_eq!(found.len(), count, "{prefix:?}: {found:?}");
        assert!(found.iter().all(|file| file.name.starts_with(prefix)));
    }
    delete_all(remote);
}

fn size_limit(remote: &dyn Remote) {
    let data = noise(300_000, 1);
    remote.put_new("packs/1.age", &data).unwrap();
    assert_eq!(remote.get("packs/1.age", 300_000).unwrap(), data);
    assert_eq!(remote.get("packs/1.age", u64::MAX).unwrap(), data);
    for max in [299_999, 1, 0] {
        let answer = remote.get("packs/1.age", max);
        assert!(
            matches!(&answer, Err(RemoteError::TooLarge(n)) if n == "packs/1.age"),
            "{max}"
        );
    }
    // The refusal must not confuse what comes next.
    assert_eq!(remote.get("packs/1.age", 300_000).unwrap(), data);
    delete_all(remote);
}

fn big_file(remote: &dyn Remote) {
    let data = noise(6_000_000, 2);
    remote.put_new("packs/big.age", &data).unwrap();
    assert_eq!(list(remote, ""), [file("packs/big.age", data.len())]);
    assert!(remote.get("packs/big.age", 10_000_000).unwrap() == data);
    delete_all(remote);
}

fn same_name_at_once(open: Open, race: Race) {
    const THREADS: u32 = 4;
    let shared = open();
    for round in 0..5 {
        let own: Vec<_> = (0..THREADS).map(|_| open()).collect();
        let start = Barrier::new(THREADS as usize);
        let name = format!("chats/round-{round}.age");
        let results: Vec<_> = thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .zip(&own)
                .map(|(n, own)| {
                    let remote = match race {
                        Race::OneProgram => &shared,
                        Race::TwoComputers => own,
                    };
                    let (start, name) = (&start, &name);
                    scope.spawn(move || {
                        let data = noise(50_000, n);
                        start.wait();
                        remote.put_new(name, &data)
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let mut winner = None;
        for (n, result) in (0..THREADS).zip(results) {
            match result {
                Ok(()) => assert!(winner.replace(n).is_none(), "two threads made {name}"),
                Err(RemoteError::AlreadyExists(_)) => {}
                Err(error) => panic!("{name}: {error}"),
            }
        }
        let winner = winner.expect("nobody made the file");
        assert!(shared.get(&name, 50_000).unwrap() == noise(50_000, winner));
        assert_eq!(list(&*shared, ""), [file(&name, 50_000)]);
        shared.delete(&name).unwrap();
    }
}
