//! What every change has seen, where the logs end, and what each cut hits.
//!
//! This covers rules 1, 2, 4 and 10 of the part "Who belongs to the brain" in `docs/design.md`.
//! What follows from them is in [`crate::membership`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::ids::{DeviceId, OpId};
use crate::keys::PublicKey;
use crate::op::{Action, FORMAT, Genesis, Heads, MAX_TIME, Op, Signed};
use crate::state::Entry;

/// More than this is too much, see rule 10. Nobody comes near it honestly. But whoever has a stolen
/// computer could send so much that the others would do nothing but work it out.
pub(crate) const MAX_MEMBER_CHANGES: usize = 2000;
/// They are small, unless somebody names thousands of others in them.
pub(crate) const MAX_MEMBER_SIZE: usize = 16 << 20;
pub(crate) const MAX_ADDED: usize = 10;
pub(crate) const MAX_TIPS: usize = 1000;
pub(crate) const MAX_SIZE: usize = 512 << 20;
/// A new change names no more last changes than this in one place. Logs have so many ends only if
/// somebody makes them on purpose, and a change that names all of them could be too large to send.
pub(crate) const MAX_ENDS: usize = 1000;

/// Some of the changes about members, by their numbers in a [`Graph`].
#[derive(Debug, Clone, Default)]
pub(crate) struct Set(Vec<u64>);

impl Set {
    pub fn has(&self, number: usize) -> bool {
        let word = self.0.get(number / 64);
        word.is_some_and(|word| word >> (number % 64) & 1 == 1)
    }

    pub fn insert(&mut self, number: usize) {
        let place = number / 64;
        if self.0.len() <= place {
            self.0.resize(place + 1, 0);
        }
        self.0[place] |= 1 << (number % 64);
    }

    pub fn remove(&mut self, number: usize) {
        if let Some(word) = self.0.get_mut(number / 64) {
            *word &= !(1 << (number % 64));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    /// Put everything into this set that is in the other one.
    pub fn add(&mut self, other: &Self) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }

    /// Put everything into this set that is in both others, and hear of each number that is new.
    pub fn add_both(&mut self, one: &Self, other: &Self, mut is_new: impl FnMut(usize)) {
        for (place, (one, other)) in one.0.iter().zip(&other.0).enumerate() {
            let both = one & other;
            if both == 0 {
                continue;
            }
            if self.0.len() <= place {
                self.0.resize(place + 1, 0);
            }
            let mut new = both & !self.0[place];
            self.0[place] |= both;
            while new != 0 {
                is_new(place * 64 + new.trailing_zeros() as usize);
                new &= new - 1;
            }
        }
    }

    pub fn without(&self, other: &Self) -> Self {
        let others = other.0.iter().chain(std::iter::repeat(&0));
        let words = self.0.iter().zip(others);
        Self(words.map(|(word, other)| word & !other).collect())
    }

    /// What is in both.
    pub fn and(&self, other: &Self) -> Self {
        let words = self.0.iter().zip(&other.0);
        Self(words.map(|(word, other)| word & other).collect())
    }

    /// Whether something is in both, but not in `known`. This is asked very often, so it looks at all
    /// words without an early end. Then the computer can take several of them at once.
    pub fn meets_apart_from(&self, other: &Self, known: &Self) -> bool {
        let count = self.0.len().min(other.0.len());
        let (own, other) = (&self.0[..count], &other.0[..count]);
        let (known, rest) = (
            &known.0[..count.min(known.0.len())],
            known.0.len().min(count),
        );
        let mut found = 0;
        for ((own, other), known) in own.iter().zip(other).zip(known) {
            found |= own & other & !known;
        }
        for (own, other) in own[rest..].iter().zip(&other[rest..]) {
            found |= own & other;
        }
        found != 0
    }

    /// Whether something is in both.
    pub fn meets(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }

    /// Whether everything is in here that is in the other one.
    pub fn has_all(&self, other: &Self) -> bool {
        let own = self.0.iter().chain(std::iter::repeat(&0));
        other
            .0
            .iter()
            .zip(own)
            .all(|(other, own)| other & !own == 0)
    }

    /// The lowest number in here that is not lower than this one.
    pub fn first_from(&self, number: usize) -> Option<usize> {
        let place = number / 64;
        let first = self.0.get(place)? & (u64::MAX << (number % 64));
        let words = std::iter::once(&first).chain(&self.0[place + 1..]);
        let mut words = words.enumerate().filter(|(_, word)| **word != 0);
        let (further, word) = words.next()?;
        Some((place + further) * 64 + word.trailing_zeros() as usize)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> {
        self.0.iter().enumerate().flat_map(|(place, word)| {
            let mut left = *word;
            std::iter::from_fn(move || {
                let bit = (left != 0).then(|| left.trailing_zeros() as usize)?;
                left &= left - 1;
                Some(place * 64 + bit)
            })
        })
    }
}

impl FromIterator<usize> for Set {
    fn from_iter<T: IntoIterator<Item = usize>>(numbers: T) -> Self {
        let mut set = Self::default();
        numbers.into_iter().for_each(|number| set.insert(number));
        set
    }
}

/// Somebody whom the genesis record or a change has brought in.
#[derive(Debug, Clone)]
pub(crate) struct Signer {
    pub key: PublicKey,
    pub is_kit: bool,
    /// The genesis record brings it in.
    pub is_first: bool,
    /// The changes that bring it in.
    pub added: Vec<usize>,
    /// Which of them its own changes have seen. Each of these changes needs one of those that it has
    /// seen.
    rests_on: BTreeSet<Vec<usize>>,
}

/// A change about members or vault keys.
#[derive(Debug, Clone)]
pub(crate) struct Change {
    pub entry: Entry,
    /// What its author had seen.
    pub past: Arc<Set>,
    pub is_by_kit: bool,
    /// The genesis record brings its author in, so it needs no grounds.
    pub is_by_first: bool,
    /// The changes in its past that bring its author in.
    pub grounds: Vec<usize>,
    /// Whom it names as shut out, and which of their changes still count.
    leaves: Vec<(DeviceId, Set)>,
}

/// What is known about any change.
#[derive(Debug, Clone)]
struct Place {
    signer: DeviceId,
    /// Its place in the log of its signer.
    index: usize,
    seq: u64,
    /// Its number, if it is about members.
    number: Option<usize>,
    past: Arc<Set>,
    /// The changes about members before it in the same log.
    own: Arc<Set>,
}

/// The last change on one branch of a log.
#[derive(Debug, Clone)]
struct End {
    index: usize,
    seq: u64,
    at: i64,
}

/// Where the logs end. This is what the next change has to name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ends {
    logs: BTreeMap<DeviceId, BTreeMap<OpId, End>>,
    /// The changes that no other change names.
    tips: BTreeMap<OpId, DeviceId>,
}

impl Ends {
    /// Whatever is signed from now on comes after this change.
    pub fn add(&mut self, entry: &Entry) {
        let Entry { id, op } = entry;
        for (_, named) in op.names() {
            self.tips.remove(named);
        }
        self.tips.insert(id.clone(), op.dev.clone());
        let log = self.logs.entry(op.dev.clone()).or_default();
        let index = log.values().map(|end| end.index + 1).max().unwrap_or(0);
        log.retain(|end, _| !op.prev.contains(end));
        let end = End {
            index,
            seq: op.seq,
            at: op.at,
        };
        log.insert(id.clone(), end);
    }

    pub fn heads(&self) -> BTreeMap<DeviceId, Heads> {
        let logs = self.logs.iter();
        logs.map(|(signer, ends)| (signer.clone(), ends.keys().cloned().collect()))
            .collect()
    }

    /// Whoever has these changes has everything.
    pub fn tips(&self) -> BTreeMap<DeviceId, Heads> {
        let mut tips: BTreeMap<DeviceId, Heads> = BTreeMap::new();
        for (id, signer) in &self.tips {
            tips.entry(signer.clone()).or_default().insert(id.clone());
        }
        tips
    }

    /// What somebody would sign now who has seen all of this.
    pub fn next(&self, signer: &DeviceId, action: Action, now: i64) -> Op {
        let mut own: Vec<(&OpId, &End)> = self.logs.get(signer).into_iter().flatten().collect();
        own.sort_by_key(|(_, end)| end.index);
        own.truncate(MAX_ENDS);
        let last = own.iter().map(|(_, end)| end.at).max();
        let mut seen = self.tips();
        seen.remove(signer);
        Op {
            v: FORMAT,
            dev: signer.clone(),
            seq: own.iter().map(|(_, end)| end.seq).max().unwrap_or(0) + 1,
            prev: own.into_iter().map(|(id, _)| id.clone()).collect(),
            seen,
            // Always later than the previous one, even if the clock was set back.
            at: last.map_or(0, |at| at + 1).max(now).min(MAX_TIME),
            action,
        }
    }
}

/// All changes that were taken in, each one after everything that it names.
#[derive(Debug, Clone)]
pub(crate) struct Graph {
    pub signers: BTreeMap<DeviceId, Signer>,
    /// The changes about members and vault keys. Their places in this list are their numbers.
    pub changes: Vec<Change>,
    ends: Ends,
    places: HashMap<OpId, Place>,
    /// For each log, how many changes it has, and which of them are about members.
    logs: BTreeMap<DeviceId, (usize, Set)>,
    /// How much text all changes have, and those about members.
    size: usize,
    member_size: usize,
    /// How many changes bring in the same signer, at most.
    most_added: usize,
}

/// Whom a change brings in, and whether that is a recovery kit.
pub(crate) fn brought_in(action: &Action) -> Option<(DeviceId, &PublicKey, bool)> {
    match action {
        Action::DeviceAdd { key, .. } => Some((key.id(), key, false)),
        Action::RecoverySet { key, .. } => Some((key.kit_id(), key, true)),
        _ => None,
    }
}

impl Graph {
    pub fn new(genesis: &Genesis) -> Self {
        let first = |key: &PublicKey, is_kit| Signer {
            key: key.clone(),
            is_kit,
            is_first: true,
            added: Vec::new(),
            rests_on: BTreeSet::new(),
        };
        Self {
            signers: BTreeMap::from([
                (genesis.device.id(), first(&genesis.device, false)),
                (genesis.recovery.kit_id(), first(&genesis.recovery, true)),
            ]),
            changes: Vec::new(),
            ends: Ends::default(),
            places: HashMap::new(),
            logs: BTreeMap::new(),
            size: 0,
            member_size: 0,
            most_added: 0,
        }
    }

    pub fn ends(&self) -> &Ends {
        &self.ends
    }

    pub fn has(&self, id: &OpId) -> bool {
        self.places.contains_key(id)
    }

    /// Who has signed a change, and its place in their log.
    pub fn find(&self, id: &OpId) -> Option<(&DeviceId, usize)> {
        let place = self.places.get(id)?;
        Some((&place.signer, place.index))
    }

    /// The number of a change about members.
    pub fn number(&self, id: &OpId) -> Option<usize> {
        self.places.get(id)?.number
    }

    /// The changes about members that the author of a change had seen.
    pub fn past(&self, id: &OpId) -> Option<&Set> {
        Some(&*self.places.get(id)?.past)
    }

    /// The changes about members that somebody has signed.
    pub fn signed_by(&self, signer: &DeviceId) -> Set {
        let log = self.logs.get(signer);
        log.map(|(_, members)| members.clone()).unwrap_or_default()
    }

    /// The changes about members that a new change has seen if it names these.
    pub fn past_of<'a>(&self, names: impl Iterator<Item = &'a OpId>) -> Arc<Set> {
        self.together(names, |place| &place.past)
    }

    /// These changes and everything before them in the same log, as far as it is about members.
    pub fn along_log(&self, heads: &Heads) -> Arc<Set> {
        self.together(heads.iter(), |place| &place.own)
    }

    /// Most changes have seen the same as the one before them. So they share one set.
    fn together<'a>(
        &self,
        names: impl Iterator<Item = &'a OpId>,
        set: impl Fn(&Place) -> &Arc<Set>,
    ) -> Arc<Set> {
        let mut all: Option<Arc<Set>> = None;
        for place in names.filter_map(|id| self.places.get(id)) {
            let set = set(place);
            let mut both = match all {
                Some(all) if all.has_all(set) => all,
                Some(mut all) if !set.has_all(&all) => {
                    Arc::make_mut(&mut all).add(set);
                    all
                }
                _ => set.clone(),
            };
            if let Some(number) = place.number.filter(|number| !both.has(*number)) {
                Arc::make_mut(&mut both).insert(number);
            }
            all = Some(both);
        }
        all.unwrap_or_default()
    }

    /// The number that a change must have if these are the last ones before it.
    pub fn next_seq(&self, prev: &Heads) -> u64 {
        let numbers = prev.iter().filter_map(|id| self.places.get(id));
        numbers.map(|place| place.seq).max().unwrap_or(0) + 1
    }

    /// Take in a change. Everything that it names is here already.
    pub fn add(&mut self, signed: &Signed, entry: &Entry) {
        self.size += size_of(signed);
        if entry.op.action.is_membership() {
            self.member_size += size_of(signed);
        }
        self.add_entry(entry);
    }

    pub fn add_entry(&mut self, entry: &Entry) {
        let Entry { id, op } = entry;
        let past = self.past_of(op.names().map(|(_, id)| id));
        let own = self.along_log(&op.prev);
        let number = op.action.is_membership().then_some(self.changes.len());
        let author = self.signers.get_mut(&op.dev);
        let is_by_kit = author.as_ref().is_some_and(|author| author.is_kit);
        let is_by_first = author.as_ref().is_some_and(|author| author.is_first);
        let mut grounds = Vec::new();
        if let Some(author) = author.filter(|_| !is_by_first) {
            let added = author.added.iter().copied();
            grounds.extend(added.filter(|added| past.has(*added)));
            if !author.rests_on.contains(&grounds) {
                author.rests_on.insert(grounds.clone());
            }
        }
        if let Some(number) = number {
            let leaves = op.action.shuts_out();
            let leaves = leaves.map(|(id, last)| (id.clone(), Set::clone(&self.along_log(last))));
            self.changes.push(Change {
                entry: entry.clone(),
                is_by_first,
                is_by_kit,
                grounds,
                leaves: leaves.collect(),
                past: past.clone(),
            });
            if let Some((id, key, is_kit)) = brought_in(&op.action) {
                let signer = self.signers.entry(id).or_insert_with(|| Signer {
                    key: key.clone(),
                    is_kit,
                    is_first: false,
                    added: Vec::new(),
                    rests_on: BTreeSet::new(),
                });
                signer.added.push(number);
                self.most_added = self.most_added.max(signer.added.len());
            }
        }
        let (count, members) = self.logs.entry(op.dev.clone()).or_default();
        let index = *count;
        *count += 1;
        if let Some(number) = number {
            members.insert(number);
        }
        self.ends.add(entry);
        let place = Place {
            signer: op.dev.clone(),
            index,
            seq: op.seq,
            number,
            past,
            own,
        };
        self.places.insert(id.clone(), place);
    }

    /// Whom a change shuts out, and which of their changes still count. A kit in the place of a
    /// device means nobody, and so does a device in the place of a kit.
    fn cut(&self, number: usize) -> impl Iterator<Item = (&DeviceId, &Set)> {
        let change = &self.changes[number];
        let is_for_kits = matches!(change.entry.op.action, Action::RecoverySet { .. });
        let leaves = change.leaves.iter().filter(move |(signer, _)| {
            let signer = self.signers.get(signer);
            signer.is_some_and(|signer| signer.is_kit == is_for_kits)
        });
        leaves.map(|(signer, left)| (signer, left))
    }

    /// Whom a change names as shut out.
    pub fn names(&self, number: usize) -> impl Iterator<Item = &DeviceId> {
        self.cut(number).map(|(signer, _)| signer)
    }

    /// The last changes of somebody that still count for a cut.
    pub fn last(&self, number: usize, signer: &DeviceId) -> Option<&Heads> {
        let mut named = self.changes[number].entry.op.action.shuts_out();
        named.find(|(id, _)| *id == signer).map(|(_, last)| last)
    }

    /// The changes about members that a cut hits.
    pub fn hits(&self, number: usize) -> Set {
        let mut hits = Set::default();
        for (signer, left) in self.cut(number) {
            hits.add(&self.signed_by(signer).without(left));
        }
        hits.remove(number);
        hits
    }

    /// The cuts that shut somebody out, each one looked at alone: they name them, or leave nothing
    /// on which they or one of their own changes could rest.
    ///
    /// It is not enough that a cut hits one of several changes that bring them in. Whoever was
    /// removed can still sign that they add a computer which is in anyway. Then their own removal
    /// would hit that change, too, and would seem to be against this computer.
    pub fn cuts_against(&self, id: &DeviceId) -> Set {
        let signer = self.signers.get(id);
        let added = signer.map_or(&[][..], |signer| &signer.added);
        let mut ways = Set::default();
        let mut open = added.to_vec();
        while let Some(number) = open.pop() {
            if !ways.has(number) {
                ways.insert(number);
                open.extend(&self.changes[number].grounds);
            }
        }
        let is_against = |cut: &usize| {
            if self.names(*cut).any(|named| named == id) {
                return true;
            }
            let hits = self.hits(*cut);
            let Some(signer) = signer.filter(|s| !s.is_first && hits.meets(&ways)) else {
                return false;
            };
            // A change comes after those on which it rests, so one look at each is enough.
            let mut fallen = Set::default();
            for way in ways.iter() {
                let change = &self.changes[way];
                let mut grounds = change.grounds.iter();
                if hits.has(way) || !change.is_by_first && grounds.all(|g| fallen.has(*g)) {
                    fallen.insert(way);
                }
            }
            let has_fallen = |rest: &Vec<usize>| rest.iter().all(|ground| fallen.has(*ground));
            has_fallen(&signer.added) || signer.rests_on.iter().any(has_fallen)
        };
        (0..self.changes.len()).filter(is_against).collect()
    }

    /// How much of what rule 10 allows is used, in percent, if these changes come in addition.
    pub fn used_with(&self, new: &[(Signed, Entry)]) -> usize {
        let members = new.iter().filter(|(_, e)| e.op.action.is_membership());
        let member_size: usize = members.clone().map(|(signed, _)| size_of(signed)).sum();
        let size: usize = new.iter().map(|(signed, _)| size_of(signed)).sum();
        let mut added: HashMap<DeviceId, usize> = HashMap::new();
        for (id, ..) in new.iter().filter_map(|(_, e)| brought_in(&e.op.action)) {
            let before = self.signers.get(&id).map_or(0, |signer| signer.added.len());
            *added.entry(id).or_insert(before) += 1;
        }
        // Whoever signs something names all changes that nobody had named before.
        let tips = if new.is_empty() {
            self.ends.tips.len()
        } else {
            1
        };
        let used = [
            (self.changes.len() + members.count(), MAX_MEMBER_CHANGES),
            (self.member_size + member_size, MAX_MEMBER_SIZE),
            (self.size + size, MAX_SIZE),
            (
                added.into_values().fold(self.most_added, usize::max),
                MAX_ADDED,
            ),
            (tips, MAX_TIPS),
        ];
        let percent = used.map(|(used, most)| (used * 100).div_ceil(most));
        percent.into_iter().max().unwrap_or(0)
    }

    /// Whether there could be no room any more to remove somebody. That is one more change, and with
    /// all the ids that it can have, it is smaller than this.
    pub fn is_full(&self) -> bool {
        const REMOVAL: usize = 256 << 10;
        self.changes.len() >= MAX_MEMBER_CHANGES
            || self.member_size + REMOVAL > MAX_MEMBER_SIZE
            || self.size + REMOVAL > MAX_SIZE
    }

    /// Whether this is more than rule 10 allows.
    pub fn is_too_much(&self) -> bool {
        self.ends.tips.len() > MAX_TIPS || self.is_too_large()
    }

    /// The same without the changes that no other one names, because one that names them can still
    /// come.
    pub fn is_too_large(&self) -> bool {
        self.changes.len() > MAX_MEMBER_CHANGES
            || self.member_size > MAX_MEMBER_SIZE
            || self.size > MAX_SIZE
            || self.most_added > MAX_ADDED
    }
}

fn size_of(signed: &Signed) -> usize {
    signed.op.len() + signed.sig.len()
}

/// Puts changes into an order in which each one comes after everything that it names.
pub(crate) struct Waiting<T> {
    /// The changes that were not used yet, and how many others each of them still needs.
    open: Vec<Option<(T, usize)>>,
    /// Which of them need a change.
    needed_by: HashMap<OpId, Vec<usize>>,
    ready: VecDeque<usize>,
}

impl<T> Waiting<T> {
    pub fn new(
        changes: impl IntoIterator<Item = T>,
        op: impl Fn(&T) -> &Op,
        is_here: impl Fn(&OpId) -> bool,
    ) -> Self {
        let mut waiting = Self {
            open: Vec::new(),
            needed_by: HashMap::new(),
            ready: VecDeque::new(),
        };
        for (place, change) in changes.into_iter().enumerate() {
            let names = op(&change).names().map(|(_, id)| id);
            let needs: HashSet<&OpId> = names.filter(|id| !is_here(id)).collect();
            if needs.is_empty() {
                waiting.ready.push_back(place);
            }
            let count = needs.len();
            for id in needs {
                let needed_by = waiting.needed_by.entry(id.clone()).or_default();
                needed_by.push(place);
            }
            waiting.open.push(Some((change, count)));
        }
        waiting
    }

    /// One of those that need nothing else any more.
    pub fn next(&mut self) -> Option<T> {
        let place = self.ready.pop_front()?;
        self.open[place].take().map(|(change, _)| change)
    }

    /// This change can be named from now on.
    pub fn is_here_now(&mut self, id: &OpId) {
        for place in self.needed_by.remove(id).unwrap_or_default() {
            if let Some((_, needs)) = &mut self.open[place] {
                *needs -= 1;
                if *needs == 0 {
                    self.ready.push_back(place);
                }
            }
        }
    }

    /// This change will never be here. Returns those that need it.
    pub fn is_void(&mut self, id: &OpId) -> Vec<T> {
        let places = self.needed_by.remove(id).unwrap_or_default().into_iter();
        places
            .filter_map(|place| self.open[place].take())
            .map(|(change, _)| change)
            .collect()
    }

    /// Those that still need something.
    pub fn rest(self) -> impl Iterator<Item = T> {
        self.open.into_iter().flatten().map(|(change, _)| change)
    }
}

/// The ends of a part of a log, those that were here first in front. A change is in the part if
/// `is_in` holds for it, and everything before it is in the part as well.
pub(crate) fn ends_of(log: &[Entry], is_in: impl Fn(&Entry) -> bool) -> Vec<&OpId> {
    let mut part: HashSet<&OpId> = HashSet::new();
    let mut followed: HashSet<&OpId> = HashSet::new();
    for entry in log {
        let prev = &entry.op.prev;
        if prev.iter().all(|prev| part.contains(prev)) && is_in(entry) {
            part.insert(&entry.id);
            followed.extend(prev);
        }
    }
    let ids = log.iter().map(|entry| &entry.id);
    ids.filter(|id| part.contains(id) && !followed.contains(id))
        .collect()
}

/// The changes of a log that every one of these cuts gives as the last ones that count, or that
/// come before those.
pub(crate) fn left_by_all<'a>(log: &[&'a Entry], cuts: &[&'a Heads]) -> HashSet<&'a OpId> {
    let mut left_by: HashMap<&OpId, Set> = HashMap::new();
    for (cut, heads) in cuts.iter().enumerate() {
        for id in *heads {
            left_by.entry(id).or_default().insert(cut);
        }
    }
    let all: Set = (0..cuts.len()).collect();
    let mut left = HashSet::new();
    for entry in log.iter().rev() {
        let Some(by) = left_by.remove(&entry.id) else {
            continue;
        };
        for prev in &entry.op.prev {
            left_by.entry(prev).or_default().add(&by);
        }
        if by.has_all(&all) {
            left.insert(&entry.id);
        }
    }
    left
}
