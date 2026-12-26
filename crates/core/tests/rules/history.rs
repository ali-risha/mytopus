//! Made-up brains: only changes and who has signed them, without any real keys.

use std::collections::BTreeMap;

use mytopus_core::ids::{ChatId, DeviceId, KeyId, OpId, random_bytes};
use mytopus_core::keys::PublicKey;
use mytopus_core::membership::Membership;
use mytopus_core::op::{Action, FORMAT, Genesis, Heads, Op};
use mytopus_core::state::{Entry, Logs};

/// Some changes of a [`History`], by their numbers.
pub type Set = u128;

pub fn one(number: usize) -> Set {
    1 << number
}

pub fn has(set: Set, number: usize) -> bool {
    set & one(number) != 0
}

/// The lowest number comes first.
pub fn numbers(mut set: Set) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let lowest = (set != 0).then(|| set.trailing_zeros() as usize)?;
        set &= set - 1;
        Some(lowest)
    })
}

/// Random numbers that are the same for the same seed.
pub struct Random(pub u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % end as u64).unwrap()
    }

    /// True in this many of a hundred cases.
    pub fn percent(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub fn pick<T: Copy>(&mut self, things: &[T]) -> Option<T> {
        (!things.is_empty()).then(|| things[self.below(things.len())])
    }

    /// Each change of a set with this probability.
    pub fn some(&mut self, of: Set, percent: usize) -> Set {
        let chosen = numbers(of).filter(|_| self.percent(percent));
        chosen.fold(0, |set, number| set | one(number))
    }
}

/// A device or a recovery kit.
pub struct Signer {
    pub id: DeviceId,
    pub key: PublicKey,
    pub is_kit: bool,
    pub is_first: bool,
    /// The changes that bring it in.
    pub added: Set,
}

pub struct Change {
    pub entry: Entry,
    pub author: usize,
    pub prev: Set,
    pub past: Set,
    /// If it is a cut: whom it names, no matter what they are, and the last changes that count.
    pub names: Vec<(usize, Set)>,
    pub is_cut: bool,
    pub is_key: bool,
}

/// What a change does. Signers and changes are given by their numbers.
pub enum What {
    Add(usize),
    Remove(usize, Set),
    NewKit(usize, Vec<(usize, Set)>),
    /// Announce the vault key with this number.
    NewKey(usize),
    Save,
}

/// The first device and the first kit.
pub const A: usize = 0;
pub const K0: usize = 1;

/// All changes of a brain. Each one only names earlier ones.
pub struct History {
    pub genesis: Genesis,
    pub signers: Vec<Signer>,
    pub changes: Vec<Change>,
}

fn key(number: usize) -> PublicKey {
    PublicKey {
        age: format!("age {number}"),
        sign: format!("sign {number}"),
    }
}

impl History {
    pub fn new() -> Self {
        let mut history = Self {
            genesis: Genesis {
                v: FORMAT,
                nonce: "nonce".into(),
                at: 7,
                recovery: key(K0),
                device: key(A),
                name: "A".into(),
                key: KeyId::of(b"first"),
            },
            signers: Vec::new(),
            changes: Vec::new(),
        };
        for is_kit in [false, true] {
            let first = history.signer(is_kit);
            history.signers[first].is_first = true;
        }
        history
    }

    /// Somebody whom no change has brought in yet.
    pub fn signer(&mut self, is_kit: bool) -> usize {
        let number = self.signers.len();
        let key = key(number);
        self.signers.push(Signer {
            id: if is_kit { key.kit_id() } else { key.id() },
            key,
            is_kit,
            is_first: false,
            added: 0,
        });
        number
    }

    pub fn all(&self) -> Set {
        (0..self.changes.len()).fold(0, |all, number| all | one(number))
    }

    pub fn author(&self, change: usize) -> &Signer {
        &self.signers[self.changes[change].author]
    }

    /// All changes that a signer has signed.
    pub fn log(&self, signer: usize) -> Set {
        let own = (0..self.changes.len()).filter(|number| self.changes[*number].author == signer);
        own.fold(0, |log, number| log | one(number))
    }

    /// These changes and everything before them.
    pub fn with_past(&self, changes: Set) -> Set {
        numbers(changes).fold(changes, |all, number| all | self.changes[number].past)
    }

    /// These changes and everything before them in the same log.
    pub fn along_log(&self, last: Set) -> Set {
        // Those that are named always have lower numbers.
        let known = (0..self.changes.len()).rev();
        known.fold(last, |all, number| match has(all, number) {
            true => all | self.changes[number].prev,
            false => all,
        })
    }

    /// The last ones of somebody among these changes.
    pub fn ends(&self, signer: usize, among: Set) -> Set {
        let own = self.log(signer) & among;
        numbers(own).fold(own, |ends, number| ends & !self.changes[number].prev)
    }

    /// Those that no other one of these has seen.
    pub fn tips(&self, among: Set) -> Set {
        numbers(among).fold(among, |tips, number| tips & !self.changes[number].past)
    }

    /// Whether a change of this author can be taken in if it has seen this.
    pub fn may_sign(&self, author: usize, seen: Set) -> bool {
        let author = &self.signers[author];
        author.is_first || author.added & self.with_past(seen) != 0
    }

    /// Everybody whom one of these changes or the genesis record has brought in.
    pub fn known(&self, among: Set) -> Vec<usize> {
        let signers = self.signers.iter().enumerate();
        let known = signers.filter(|(_, signer)| signer.is_first || signer.added & among != 0);
        known.map(|(number, _)| number).collect()
    }

    /// Sign what the program signs if it knows these changes.
    pub fn act(&mut self, author: usize, known: Set, at: i64, what: What) -> usize {
        let prev = self.ends(author, known);
        let seen = self.tips(known) & !self.log(author);
        self.sign(author, prev, seen, at, what)
    }

    fn heads(&self, last: Set) -> Heads {
        let ids = numbers(last).map(|number| self.changes[number].entry.id.clone());
        ids.collect()
    }

    /// Sign anything. `seen` are changes of others.
    pub fn sign(&mut self, author: usize, prev: Set, seen: Set, at: i64, what: What) -> usize {
        let number = self.changes.len();
        assert!(number < 128, "there is no room for more changes in a set");
        let id = |signer: usize| self.signers[signer].id.clone();
        let mut names = Vec::new();
        let action = match &what {
            What::Add(new) => Action::DeviceAdd {
                key: self.signers[*new].key.clone(),
                name: format!("Computer {new}"),
            },
            What::Remove(device, last) => {
                names.push((*device, *last));
                let (device, last) = (id(*device), self.heads(*last));
                Action::DeviceRemove { device, last }
            }
            What::NewKit(kit, old) => {
                names.clone_from(old);
                let old = old.iter().map(|(kit, last)| (id(*kit), self.heads(*last)));
                Action::RecoverySet {
                    key: self.signers[*kit].key.clone(),
                    proof: String::new(),
                    old: old.collect(),
                }
            }
            What::NewKey(key) => Action::Epoch {
                key: KeyId::of(format!("key {key}").as_bytes()),
                proof: format!("proof {number}"),
            },
            What::Save => Action::ForgetChat {
                chat: ChatId::from_bytes(&random_bytes()),
            },
        };
        let mut others: BTreeMap<DeviceId, Heads> = BTreeMap::new();
        for change in numbers(seen).map(|seen| &self.changes[seen]) {
            let heads = others.entry(id(change.author)).or_default();
            heads.insert(change.entry.id.clone());
        }
        let last = numbers(prev).map(|own| self.changes[own].entry.op.seq);
        let mut op = Op {
            v: FORMAT,
            dev: id(author),
            seq: last.max().unwrap_or(0) + 1,
            prev: self.heads(prev),
            seen: others,
            at,
            action,
        };
        // Two changes are never the same.
        let mut id = OpId::of(op.to_text().as_bytes());
        while self.changes.iter().any(|change| change.entry.id == id) {
            op.at += 1;
            id = OpId::of(op.to_text().as_bytes());
        }
        let named = names.iter().fold(prev | seen, |all, (_, last)| all | last);
        self.changes.push(Change {
            entry: Entry { id, op },
            author,
            prev,
            past: self.with_past(named),
            names,
            is_cut: matches!(what, What::Remove(..) | What::NewKit(..)),
            is_key: matches!(what, What::NewKey(_)),
        });
        if let What::Add(new) | What::NewKit(new, _) = what {
            self.signers[new].added |= one(number);
        }
        number
    }

    /// What the program says about these changes if they arrive in some random order.
    pub fn compute(&self, among: Set, random: &mut Random) -> Membership {
        let mut logs = Logs::new();
        let (mut open, mut done) = (among, 0);
        while open != 0 {
            let ready = numbers(open).filter(|n| self.changes[*n].past & !done == 0);
            let next = random.pick(&ready.collect::<Vec<_>>()).unwrap();
            let entry = self.changes[next].entry.clone();
            logs.entry(entry.op.dev.clone()).or_default().push(entry);
            open &= !one(next);
            done |= one(next);
        }
        Membership::compute(&self.genesis, &logs)
    }
}

/// Anything that can be signed at all, also what no honest device would ever sign.
pub fn any_history(random: &mut Random, size: usize) -> History {
    let mut history = History::new();
    let mut keys = 0;
    while history.changes.len() < size {
        let all = history.all();
        let known = history.known(all);
        let author = random.pick(&known).unwrap();
        // Most of them name what they know in some earlier state, the others make something up.
        let is_honest = random.percent(60);
        let past = match random.percent(50) {
            true => all,
            false => {
                let part = random.some(all, 60);
                history.with_past(part)
            }
        };
        let own = history.log(author);
        let (prev, mut seen) = match is_honest {
            true => (history.ends(author, past), history.tips(past) & !own),
            false => (random.some(own, 30), random.some(all & !own, 15)),
        };
        if !history.may_sign(author, prev | seen) {
            let added: Vec<usize> = numbers(history.signers[author].added & !own).collect();
            // Perhaps only its own changes bring it in once more.
            let Some(added) = random.pick(&added) else {
                continue;
            };
            seen |= one(added);
        }
        let last = |random: &mut Random, history: &History, signer: usize| {
            let part = random.some(history.log(signer), 60);
            match random.percent(60) {
                true => history.ends(signer, part),
                false => random.some(part, 40),
            }
        };
        let is_kit = history.signers[author].is_kit;
        let what = match random.below(100) {
            0..15 => What::Add(history.signer(false)),
            15..22 => {
                let devices = known.iter().filter(|s| !history.signers[**s].is_kit);
                What::Add(random.pick(&devices.copied().collect::<Vec<_>>()).unwrap())
            }
            22..52 => {
                // Sometimes a kit, which means nobody, or somebody who is not known at all.
                let whom = match random.percent(4) {
                    true => history.signer(false),
                    false => random.pick(&known).unwrap(),
                };
                What::Remove(whom, last(random, &history, whom))
            }
            52..62 => {
                let mut old = Vec::new();
                for signer in known.iter().copied() {
                    let percent = if history.signers[signer].is_kit {
                        60
                    } else {
                        5
                    };
                    if random.percent(percent) {
                        old.push((signer, last(random, &history, signer)));
                    }
                }
                let kits = known.iter().filter(|s| history.signers[**s].is_kit);
                let kits: Vec<usize> = kits.copied().collect();
                let kit = match random.percent(80) {
                    true => history.signer(true),
                    false => random.pick(&kits).unwrap(),
                };
                What::NewKit(kit, old)
            }
            62..85 if !is_kit => {
                keys += 1;
                // Sometimes a key that was announced before.
                What::NewKey(if random.percent(80) {
                    keys
                } else {
                    random.below(keys)
                })
            }
            _ if !is_kit => What::Save,
            _ => continue,
        };
        // Many have the same time, and some an older one than what they have seen.
        let at = i64::try_from(random.below(20)).unwrap();
        history.sign(author, prev, seen, at, what);
    }
    history
}
