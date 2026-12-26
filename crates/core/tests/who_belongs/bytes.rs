//! Rule 3 with real bytes, and rule 10 close to its limits.

use std::collections::BTreeMap;

use mytopus_core::ids::OpId;
use mytopus_core::op::{Action, Heads, MAX_PAYLOAD, MAX_TIME, Op, Signed};
use mytopus_core::store::{Incoming, Ingested, Store, StoreError};
use tempfile::TempDir;

use super::compare::same_store;
use super::histories::Dice;
use super::real::{Real, holder, start, vault_key};
use super::reference::{Act, Signer};
use super::set::Set;
use super::story::Story;

fn new_store() -> (TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let key = holder(0).secret.clone();
    let store = Store::create(dir.path(), key, &start().signed).unwrap();
    (dir, store)
}

fn ingest(store: &mut Store, ops: Vec<Signed>) -> Result<Ingested, StoreError> {
    store.ingest(Incoming {
        ops,
        ..Incoming::default()
    })
}

/// A story in which everybody has signed something, and everything is right.
struct Peace {
    story: Story,
    real: Real,
    of_a: usize,
    of_h: usize,
    of_x: usize,
}

impl Peace {
    fn new() -> Self {
        let mut story = Story::new();
        let (of_x, of_h) = (story.saves("X"), story.saves("H"));
        story.saves("X");
        story.adds_with("K0", "A", "M");
        story.hears_everything("A");
        let of_a = story.saves("A");
        story.history.device("N");
        story.history.kit("K1");
        let real = Real::new(&story.history, false);
        Self {
            story,
            real,
            of_a,
            of_h,
            of_x,
        }
    }

    fn id(&self, change: usize) -> OpId {
        self.real.op_id(change)
    }

    /// The next change of somebody who has seen everything.
    fn next(&self, by: Signer, act: Act) -> Op {
        let mut real = self.real.clone();
        let place = real.sign(by, real.history.all(), act, 0);
        real.op(place).clone()
    }

    fn sign(&self, by: Signer, op: &Op) -> Signed {
        Signed::new(&start().vault, &self.real.holder(by).secret, op)
    }

    /// Changes that are fine apart from one thing. Everything that they name is there, so each of
    /// them can be judged at once.
    fn wrong_changes(&self) -> Vec<(&'static str, Signed)> {
        let signer = |name: &str| self.story.signer(name);
        let (a, h, x, k0) = (signer("A"), signer("H"), signer("X"), signer("K0"));
        let (n, k1) = (self.real.history.signers().len() - 2, k0.max(5) + 1);
        let id = |signer: Signer| self.real.id(signer).clone();
        let heads = |change: usize| Heads::from([self.id(change)]);
        let mut all: Vec<(&'static str, Signed)> = Vec::new();

        let right = self.next(x, Act::Save);
        let signed = self.sign(x, &right);
        let with = |op: String, sig: &str| Signed {
            op,
            sig: sig.to_owned(),
        };
        let text = |text: String| {
            let mut op = right.clone();
            op.at += 1;
            let signed = self.sign(x, &op);
            with(text, &signed.sig)
        };
        all.push(("signed by somebody else", self.sign(h, &right)));
        let other = mytopus_core::ids::VaultId::of(b"another brain");
        let secret = &self.real.holder(x).secret;
        all.push(("of another brain", Signed::new(&other, secret, &right)));
        all.push(("not signed", with(signed.op.clone(), "")));
        all.push((
            "half a signature",
            with(signed.op.clone(), &signed.sig[..64]),
        ));
        let capitals = signed.sig.to_uppercase();
        all.push((
            "a signature in capitals",
            with(signed.op.clone(), &capitals),
        ));
        let half = signed.op[..signed.op.len() / 2].to_owned();
        all.push(("half a text", text(half)));
        all.push(("no text", text(String::new())));
        all.push(("deep brackets", text("[".repeat(200_000))));
        let space = format!("{} ", signed.op);
        all.push(("one more space", with(space, &signed.sig)));

        let mut change = |what, by: Signer, act: Act, spoil: &dyn Fn(&mut Op)| {
            let mut op = self.next(by, act);
            spoil(&mut op);
            all.push((what, self.sign(by, &op)));
        };
        change("format 0", x, Act::Save, &|op| op.v = 0);
        change("number 0", x, Act::Save, &|op| op.seq = 0);
        change("a number left out", x, Act::Save, &|op| op.seq += 1);
        change("a number twice", x, Act::Save, &|op| op.seq -= 1);
        change("a huge number", x, Act::Save, &|op| op.seq = u64::MAX);
        change("no prev, but a number", x, Act::Save, &|op| op.prev.clear());
        change("before 1970", x, Act::Save, &|op| op.at = -1);
        change("after the year 9999", x, Act::Save, &|op| {
            op.at = MAX_TIME + 1
        });
        change("prev of somebody else", x, Act::Save, &|op| {
            op.prev.insert(self.id(self.of_h));
        });
        change("seen of itself", x, Act::Save, &|op| {
            op.seen.insert(id(x), heads(self.of_x));
        });
        change("seen under a wrong id", x, Act::Save, &|op| {
            op.seen.entry(id(a)).or_default().insert(self.id(self.of_h));
        });
        change("seen under an unknown id", x, Act::Save, &|op| {
            op.seen.insert(id(n), heads(self.of_h));
        });
        change("seen under the id of a kit", x, Act::Save, &|op| {
            op.seen.insert(id(k0), heads(self.of_h));
        });
        change("nobody has added it", n, Act::Save, &|_| {});
        change("has not seen that it was added", x, Act::Save, &|op| {
            (op.seq, op.prev, op.seen) = (1, Heads::new(), BTreeMap::new());
        });
        let kit = self.real.holder(k0).public.id();
        change("a kit as a device", k0, Act::Unknown, &|op| {
            op.dev = kit.clone()
        });

        let removes = |who, last| Act::Remove { who, last };
        let of_h = Set::one(self.of_h);
        change("last of somebody else", a, removes(x, of_h), &|_| {});
        let of_a = Set::one(self.of_a);
        change("last of itself", a, removes(h, of_a), &|_| {});
        let replaces = |who, last| Act::NewKit {
            kit: k1,
            old: vec![(who, last)],
        };
        change("old of somebody else", a, replaces(k0, of_h), &|_| {});
        let new_kit = || replaces(k0, Set::EMPTY);
        change("the proof of another kit", a, new_kit(), &|op| {
            if let Action::RecoverySet { key, .. } = &mut op.action {
                *key = holder(62).public.clone();
            }
        });
        change("no proof", a, new_kit(), &|op| {
            if let Action::RecoverySet { proof, .. } = &mut op.action {
                proof.clear();
            }
        });
        change("half a key", a, Act::Add(n), &|op| {
            if let Action::DeviceAdd { key, .. } = &mut op.action {
                key.age.truncate(100);
            }
        });
        change("no key to check signatures", a, Act::Add(n), &|op| {
            if let Action::DeviceAdd { key, .. } = &mut op.action {
                key.sign.truncate(63);
            }
        });
        change("more than 1 MB", a, Act::Add(n), &|op| {
            if let Action::DeviceAdd { name, .. } = &mut op.action {
                *name = "n".repeat(MAX_PAYLOAD);
            }
        });
        all
    }
}

/// Each of these is thrown away alone, and none of them stops anything right that comes with it, no
/// matter in which order they arrive.
#[test]
fn wrong_bytes_are_thrown_away_and_stop_nothing() {
    let peace = Peace::new();
    let real = &peace.real;
    let everything = real.history.all();
    let right: Vec<Signed> = everything.iter().map(|c| real.signed(c)).collect();
    let (_dir, mut store) = new_store();
    let report = ingest(&mut store, right.clone()).unwrap();
    assert_eq!((report.added, report.refused), (right.len(), 0));
    let wrong = peace.wrong_changes();
    for (what, change) in &wrong {
        let report = ingest(&mut store, vec![change.clone()]).unwrap();
        let expected = Ingested {
            refused: 1,
            ..Ingested::default()
        };
        assert_eq!(report, expected, "{what}");
        same_store(real, everything, &store).expect(what);
    }

    let mut dice = Dice::new(1);
    for _ in 0..5 {
        let mut all: Vec<&Signed> = right.iter().chain(wrong.iter().map(|(_, w)| w)).collect();
        for place in (1..all.len()).rev() {
            all.swap(place, dice.below(place + 1));
        }
        let (_dir, mut store) = new_store();
        let (mut added, mut refused, mut left) = (0, 0, Vec::new());
        for piece in all.chunks(1 + dice.below(all.len())) {
            left.extend(piece.iter().map(|change| Signed::clone(change)));
            let report = ingest(&mut store, left).unwrap();
            added += report.added;
            refused += report.refused;
            left = report.left.ops;
        }
        assert_eq!((added, refused, left.len()), (right.len(), wrong.len(), 0));
        same_store(real, everything, &store).unwrap();
    }
}

/// "A change in a newer format has to wait, and so has everything that names it. If its signature is
/// right and its author belongs, Mytopus asks for an update."
#[test]
fn a_newer_format_waits() {
    let mut peace = Peace::new();
    peace.story.removes("A", "M");
    peace.real = Real::new(&peace.story.history, false);
    let real = &peace.real;
    let (_dir, mut store) = new_store();
    let all = real.history.all();
    ingest(&mut store, all.iter().map(|c| real.signed(c)).collect()).unwrap();
    let [x, m] = ["X", "M"].map(|name| peace.story.signer(name));
    let newer = |by: Signer, signer: Signer| {
        let mut op = peace.next(by, Act::Save);
        op.v = 2;
        peace.sign(signer, &op)
    };
    let next = |change: &Signed| {
        let mut op = peace.next(x, Act::Save);
        op.seq += 1;
        op.prev = [change.id()].into();
        peace.sign(x, &op)
    };
    let of_x = newer(x, x);
    let report = ingest(&mut store, vec![next(&of_x), of_x.clone()]).unwrap();
    assert_eq!(
        (report.added, report.refused, report.left.ops.len()),
        (0, 0, 2)
    );
    assert!(report.newer);
    // It is not from X, or X has no say any more.
    let report = ingest(&mut store, vec![newer(x, m)]).unwrap();
    assert_eq!((report.refused, report.newer), (1, false));
    let report = ingest(&mut store, vec![newer(m, m)]).unwrap();
    assert_eq!((report.refused, report.newer), (0, false));
    same_store(real, all, &store).unwrap();
}

/// Changes that a thief signs with the key of H, as many as they like.
struct Flood {
    /// What brings H in.
    ground: Signed,
    by: Signer,
    real: Real,
}

impl Flood {
    fn new() -> Self {
        let story = Story::with(&["H"]);
        let real = Real::new(&story.history, false);
        Self {
            ground: real.signed(0),
            by: story.signer("H"),
            real,
        }
    }

    fn sign(&self, number: u64, prev: &[OpId], at: i64, action: Action) -> Signed {
        let op = Op {
            v: 1,
            dev: self.real.id(self.by).clone(),
            seq: number,
            prev: prev.iter().cloned().collect(),
            seen: BTreeMap::from([(self.real.id(0).clone(), self.real.heads(Set::one(0)))]),
            at,
            action,
        };
        Signed::new(&start().vault, &self.real.holder(self.by).secret, &op)
    }

    /// One after the other.
    fn row(&self, actions: impl Iterator<Item = Action>) -> Vec<Signed> {
        let mut row: Vec<Signed> = Vec::new();
        for (action, number) in actions.zip(1..) {
            let prev: Vec<OpId> = row.last().map(Signed::id).into_iter().collect();
            row.push(self.sign(number, &prev, 0, action));
        }
        row
    }

    fn store(&self) -> (TempDir, Store) {
        let (dir, mut store) = new_store();
        ingest(&mut store, vec![self.ground.clone()]).unwrap();
        (dir, store)
    }
}

/// Nothing of it is taken in. The store goes on with what it had, and takes in what is not too much.
fn check_limit(flood: &Flood, most: &[Signed], one_more: &Signed) {
    let (_dir, mut store) = flood.store();
    let before = store.state().membership.clone();
    let too_many: Vec<Signed> = most.iter().chain([one_more]).cloned().collect();
    let result = ingest(&mut store, too_many);
    assert!(matches!(result, Err(StoreError::TooMuch)), "{result:?}");
    assert_eq!(store.entries().count(), 1);
    assert!(store.state().membership == before);

    let report = ingest(&mut store, most.to_vec()).unwrap();
    assert_eq!((report.added, store.used()), (most.len(), 100));
    let result = ingest(&mut store, vec![one_more.clone()]);
    assert!(matches!(result, Err(StoreError::TooMuch)), "{result:?}");
    assert_eq!(store.entries().count(), 1 + most.len());
}

#[test]
fn ten_additions_of_one_signer_are_the_limit() {
    let flood = Flood::new();
    let add = Action::DeviceAdd {
        key: holder(60).public.clone(),
        name: "F".to_owned(),
    };
    let row = flood.row(std::iter::repeat_n(add, 11));
    check_limit(&flood, &row[..10], &row[10]);
}

#[test]
fn a_thousand_loose_ends_are_the_limit() {
    let flood = Flood::new();
    let loose = (0..1001).map(|at| flood.sign(1, &[], at, Action::Unknown));
    let loose: Vec<Signed> = loose.collect();
    check_limit(&flood, &loose[..1000], &loose[1000]);
    // It is fine if something names them.
    let ids: Vec<OpId> = loose.iter().map(Signed::id).collect();
    let ties_them = flood.sign(2, &ids, 0, Action::Unknown);
    let (_dir, mut store) = flood.store();
    let all = loose.iter().chain([&ties_them]).cloned().collect();
    assert_eq!(ingest(&mut store, all).unwrap().added, 1002);
}

#[test]
fn two_thousand_changes_about_members_are_the_limit() {
    let flood = Flood::new();
    let first = flood.real.id(0).clone();
    // The addition of H is one of them, too.
    let row = flood.row((0..2000).map(|number| match number % 2 {
        0 => Action::DeviceRemove {
            device: first.clone(),
            last: Heads::new(),
        },
        _ => Action::Epoch {
            key: vault_key(1).id().clone(),
            proof: String::new(),
        },
    }));
    check_limit(&flood, &row[..1999], &row[1999]);
}

/// "A MB is 1,048,576 bytes here, and only the payloads and signatures are counted."
#[test]
fn sixteen_megabytes_about_members_are_the_limit() {
    let flood = Flood::new();
    let size = |signed: &Signed| signed.op.len() + signed.sig.len();
    let announces = |length| Action::Epoch {
        key: vault_key(1).id().clone(),
        proof: "0".repeat(length),
    };
    let mut row: Vec<Signed> = Vec::new();
    let mut left = 16 * 1_048_576 - size(&flood.ground);
    while left > 0 {
        let prev: Vec<OpId> = row.last().map(Signed::id).into_iter().collect();
        let sign = |length| flood.sign(row.len() as u64 + 1, &prev, 0, announces(length));
        let short = size(&sign(0));
        // The last two share what is left, because one alone could be too small.
        let wanted = match left {
            0..=1_000_000 => left,
            1_000_001..=2_000_000 => left / 2,
            _ => 1_000_000,
        };
        row.push(sign(wanted - short));
        left -= wanted;
    }
    let ends = [row.last().expect("there are many").id()];
    let number = row.len() as u64 + 1;
    check_limit(&flood, &row, &flood.sign(number, &ends, 0, announces(0)));

    // There is still room for everything else.
    let (_dir, mut store) = flood.store();
    row.push(flood.sign(number, &ends, 0, Action::Unknown));
    assert_eq!(ingest(&mut store, row).unwrap().added, number as usize);
}
