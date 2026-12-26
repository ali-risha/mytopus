//! The rules once more, word by word and without any thought of speed.

use std::collections::BTreeMap;

use mytopus_core::ids::OpId;
use mytopus_core::membership::{Event, Membership, NEWEST_KEYS, Out};
use mytopus_core::op::Action;

use crate::history::{History, Set, has, numbers, one};

pub struct Slow<'a> {
    history: &'a History,
    /// The changes that have arrived.
    among: Set,
}

/// What follows from rules 6 and 7.
pub struct Verdict {
    pub counts: Set,
    pub taken_back: Set,
}

impl<'a> Slow<'a> {
    pub fn new(history: &'a History, among: Set) -> Self {
        Self { history, among }
    }

    pub fn cuts(&self) -> impl Iterator<Item = usize> {
        numbers(self.among).filter(|number| self.history.changes[*number].is_cut)
    }

    /// Rule 4: whom a cut names, and the last changes that count.
    fn named(&self, cut: usize) -> impl Iterator<Item = (usize, Set)> {
        let change = &self.history.changes[cut];
        let is_for_kits = matches!(change.entry.op.action, Action::RecoverySet { .. });
        let names = change.names.iter().copied();
        names.filter(move |(signer, _)| self.history.signers[*signer].is_kit == is_for_kits)
    }

    pub fn names(&self, cut: usize, signer: usize) -> bool {
        self.named(cut).any(|(named, _)| named == signer)
    }

    /// Rule 4.
    pub fn hits(&self, cut: usize) -> Set {
        let hits = self.named(cut).fold(0, |hits, (signer, last)| {
            hits | (self.history.log(signer) & !self.history.along_log(last))
        });
        hits & self.among & !one(cut)
    }

    /// Rule 5: what stands if this is hit. It is also what counts by rule 7 if this is what is hit
    /// by cuts that are not taken back.
    pub fn standing(&self, hit: Set) -> Set {
        let mut standing = 0;
        // The changes that bring in an author come before those that the author signs.
        for number in numbers(self.among & !hit) {
            let (change, author) = (&self.history.changes[number], self.history.author(number));
            if author.is_first || author.added & change.past & standing != 0 {
                standing |= one(number);
            }
        }
        standing
    }

    /// Rule 7: what a kit signs only counts if it adds or removes a device or makes a new kit.
    fn idle(&self) -> Set {
        let idle = numbers(self.among).filter(|number| {
            let action = &self.history.changes[*number].entry.op.action;
            let is_addition = matches!(action, Action::DeviceAdd { .. });
            let is_cut = self.history.changes[*number].is_cut;
            self.history.author(*number).is_kit && !is_addition && !is_cut
        });
        idle.fold(0, |idle, number| idle | one(number))
    }

    fn all_hits(&self, cuts: impl Iterator<Item = usize>) -> Set {
        cuts.fold(0, |hits, cut| hits | self.hits(cut))
    }

    /// Rules 6 and 7. Cuts that are ignored hit nothing in rule 7.
    pub fn judge(&self, ignored: Set) -> Verdict {
        let mut counts = 0;
        loop {
            let mut taken_back = 0;
            for cut in self.cuts() {
                let applied = self.cuts().filter(|by| {
                    let has_seen = has(self.history.changes[*by].past, cut);
                    has(counts, *by) && (has_seen || self.history.author(*by).is_kit)
                });
                if !has(self.standing(self.all_hits(applied)), cut) {
                    taken_back |= one(cut);
                }
            }
            let holding = self.cuts().filter(|cut| !has(taken_back | ignored, *cut));
            let now = self.standing(self.all_hits(holding)) & !self.idle();
            assert_eq!(counts & !now, 0, "something does not count any more");
            if counts == now {
                return Verdict { counts, taken_back };
            }
            counts = now;
        }
    }

    pub fn holding(&self, verdict: &Verdict) -> impl Iterator<Item = usize> {
        self.cuts().filter(|cut| !has(verdict.taken_back, *cut))
    }

    /// Rule 8.
    pub fn belongs(&self, signer: usize, verdict: &Verdict, ignored: Set) -> bool {
        let who = &self.history.signers[signer];
        let mut naming = self.holding(verdict).filter(|cut| !has(ignored, *cut));
        (who.is_first || who.added & verdict.counts != 0)
            && !naming.any(|cut| self.names(cut, signer))
    }

    /// The changes that bring somebody in, and those that bring in their authors.
    fn ways(&self, signer: usize) -> Set {
        let (mut ways, mut open) = (0, self.history.signers[signer].added & self.among);
        while open != 0 {
            ways |= open;
            let before = numbers(open).filter(|way| !self.history.author(*way).is_first);
            let before = before.fold(0, |all, way| {
                all | (self.history.author(way).added & self.history.changes[way].past)
            });
            open = before & !ways;
        }
        ways
    }

    /// Rule 8: why somebody is out.
    fn reasons(&self, signer: usize, verdict: &Verdict) -> Vec<usize> {
        let who = &self.history.signers[signer];
        let ways = match who.is_first || who.added & verdict.counts != 0 {
            true => 0,
            false => self.ways(signer),
        };
        let holding = self.holding(verdict);
        let mut reasons: Vec<usize> = holding
            .filter(|cut| self.names(*cut, signer) || self.hits(*cut) & ways != 0)
            .collect();
        reasons.sort_by_key(|cut| self.rank(*cut, verdict));
        reasons
    }

    /// First those that count, then the oldest.
    fn rank(&self, change: usize, verdict: &Verdict) -> (bool, i64, &OpId) {
        let entry = &self.history.changes[change].entry;
        (!has(verdict.counts, change), entry.op.at, &entry.id)
    }

    /// Rule 9: whether a key is clean if its maker had seen this.
    pub fn is_clean(&self, past: Set, truth: &Verdict) -> bool {
        let unseen = self.holding(truth).filter(|cut| !has(past, *cut));
        let unseen = unseen.fold(0, |all, cut| all | one(cut));
        let then = self.judge(unseen);
        let mut signers = 0..self.history.signers.len();
        signers.all(|s| self.belongs(s, truth, 0) || !self.belongs(s, &then, unseen))
    }

    fn event(&self, change: usize, truth: &Verdict) -> Event {
        let entry = &self.history.changes[change].entry;
        Event {
            change: Some(entry.id.clone()),
            by: entry.op.dev.clone(),
            at: entry.op.at,
            counts: has(truth.counts, change),
        }
    }

    /// Fails if the program says something else.
    pub fn compare(&self, real: &Membership) -> Verdict {
        let truth = self.judge(0);
        for number in numbers(self.among) {
            let id = &self.history.changes[number].entry.id;
            assert_eq!(
                real.counts(id),
                has(truth.counts, number),
                "change {number}"
            );
        }
        for signer in 0..self.history.signers.len() {
            self.compare_signer(signer, &truth, real);
        }
        self.compare_keys(&truth, real);
        truth
    }

    fn compare_signer(&self, number: usize, truth: &Verdict, real: &Membership) {
        let signer = &self.history.signers[number];
        let is_known = signer.is_first || signer.added & self.among != 0;
        let (member, kit) = (real.members.get(&signer.id), real.kits.get(&signer.id));
        assert_eq!(member.is_some(), is_known && !signer.is_kit);
        assert_eq!(kit.is_some(), is_known && signer.is_kit);
        let found = member.map(|member| (&member.added, &member.out));
        let Some((added, out)) = found.or_else(|| kit.map(|kit| (&kit.made, &kit.out))) else {
            assert!(!real.belongs(&signer.id) && !real.is_contested(&signer.id));
            return;
        };
        let is_in = self.belongs(number, truth, 0);
        assert_eq!(real.belongs(&signer.id), is_in, "signer {number}");
        assert_eq!(real.is_out(&signer.id), !is_in, "signer {number}");
        let reasons = self.reasons(number, truth);
        assert_eq!(reasons.is_empty(), is_in, "signer {number}");
        let is_contested = !is_in && !reasons.iter().any(|cut| has(truth.counts, *cut));
        assert_eq!(
            real.is_contested(&signer.id),
            is_contested,
            "signer {number}"
        );
        assert_eq!(out.len(), reasons.len(), "signer {number}");
        for (Out { who, by, by_is_out }, cut) in out.iter().zip(reasons) {
            assert_eq!(*by, self.event(cut, truth), "signer {number}");
            let author = self.history.changes[cut].author;
            assert_eq!(*by_is_out, !self.belongs(author, truth, 0));
            if self.names(cut, number) {
                assert_eq!(*who, signer.id);
            } else {
                let mut hit = numbers(self.hits(cut) & self.ways(number));
                assert!(hit.any(|way| self.history.author(way).id == *who));
            }
        }
        let ways = numbers(signer.added & self.among);
        let oldest = ways.min_by_key(|way| self.rank(*way, truth));
        let expected = match oldest {
            Some(oldest) if !signer.is_first => self.event(oldest, truth),
            _ => Event {
                change: None,
                by: self.history.genesis.device.id(),
                at: self.history.genesis.at,
                counts: true,
            },
        };
        assert_eq!(*added, expected, "signer {number}");
    }

    fn compare_keys(&self, truth: &Verdict, real: &Membership) {
        let announced = numbers(truth.counts).filter(|n| self.history.changes[*n].is_key);
        let mut announced: Vec<usize> = announced.collect();
        let known = announced.iter().fold(0, |all, number| all | one(*number));
        announced.sort_by_key(|number| {
            let change = &self.history.changes[*number];
            let before = numbers(change.past & known).count();
            (before, change.entry.op.at, &change.entry.id)
        });
        let key_of = |number: usize| match &self.history.changes[number].entry.op.action {
            Action::Epoch { key, proof } => (key, proof),
            _ => unreachable!(),
        };
        // If a key was announced several times, all of the announcements have to pass. Only the
        // newest ones can, and the genesis record is the oldest.
        let first = &self.history.genesis.key;
        let too_old = (announced.len() + 1).saturating_sub(NEWEST_KEYS);
        let mut clean = BTreeMap::from([(first, too_old == 0 && self.is_clean(0, truth))]);
        for (place, number) in (1..).zip(&announced) {
            let past = self.history.changes[*number].past;
            let is_clean = place >= too_old && self.is_clean(past, truth);
            *clean.entry(key_of(*number).0).or_insert(true) &= is_clean;
        }
        assert_eq!(real.epochs.len(), announced.len() + 1);
        assert_eq!((&real.epochs[0].key, &real.epochs[0].proof), (first, &None));
        for epoch in &real.epochs {
            assert_eq!(epoch.is_clean, clean[&epoch.key], "{epoch:?}");
        }
        let place = |number: usize| {
            let (key, proof) = key_of(number);
            let mut epochs = real.epochs.iter();
            let place = epochs
                .position(|epoch| epoch.proof.as_ref() == Some(proof))
                .unwrap();
            let entry = &self.history.changes[number].entry;
            let epoch = &real.epochs[place];
            let found = (&epoch.key, &epoch.by, epoch.at);
            assert_eq!(found, (key, &entry.op.dev, entry.op.at));
            place
        };
        for number in &announced {
            let before = numbers(self.history.changes[*number].past);
            for known in before.filter(|known| announced.contains(known)) {
                assert!(place(known) < place(*number), "an older key comes later");
            }
        }
    }
}
