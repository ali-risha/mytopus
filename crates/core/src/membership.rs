//! Who belongs to the brain, and which changes count.
//!
//! This follows from the signed changes alone, in whatever order they have arrived. The rules are in
//! the part "Who belongs to the brain" of `docs/design.md`, and the numbers here are the ones there.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::Arc;

use crate::graph::{Graph, Set, Signer, Waiting, left_by_all};
use crate::ids::{DeviceId, KeyId, OpId};
use crate::keys::PublicKey;
use crate::op::{Action, Genesis, Heads};
use crate::setup::clean_computer_name;
use crate::state::{Entry, Logs};

/// If somebody is out, not more reasons than this are listed. A thief could sign thousands.
pub const MAX_REASONS: usize = 100;

/// Only so many of the newest announcements of vault keys are examined, see rule 9. To find out
/// whether a key is clean takes a while, and a thief could announce thousands.
pub const NEWEST_KEYS: usize = 5;

/// When something happened, and who did it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Nothing if it is in the genesis record. The first device has signed that one.
    pub change: Option<OpId>,
    /// A device or a recovery kit.
    pub by: DeviceId,
    /// By the clock of whoever signed it.
    pub at: i64,
    pub counts: bool,
}

/// One reason why somebody is out, see rule 8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Out {
    /// Who was shut out: itself, or somebody through whom it was brought in.
    pub who: DeviceId,
    pub by: Event,
    /// Whether the one who signed this is out as well.
    pub by_is_out: bool,
}

/// A device that some change has brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub key: PublicKey,
    pub name: String,
    /// The oldest change that brings it in and counts, or else the oldest one.
    pub added: Event,
    /// It belongs to the brain if this is empty. First come the reasons that count, then the oldest.
    pub out: Vec<Out>,
}

/// A recovery kit that some change has brought in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kit {
    pub key: PublicKey,
    pub made: Event,
    pub out: Vec<Out>,
}

/// A vault key that a device announced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Epoch {
    pub key: KeyId,
    /// The device that made it.
    pub by: DeviceId,
    /// Shows that this device really has the key, see [`crate::keys::VaultKey::proof`]. The first
    /// key has none, because the genesis record names it.
    pub proof: Option<String>,
    pub at: i64,
    /// It is one of the newest, and nobody who is out can have got it from one of the others, see
    /// rule 9.
    pub is_clean: bool,
}

/// Who belongs to the brain, and which changes count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    /// All devices that some change has brought in, also if that change does not count.
    pub members: BTreeMap<DeviceId, Member>,
    /// All recovery kits in the same way, by their [`PublicKey::kit_id`].
    pub kits: BTreeMap<DeviceId, Kit>,
    /// The vault keys from all announcements that count, the newest last. Whether the proof is right
    /// can only be told with the key, see [`crate::ring::Ring::known`].
    pub epochs: Vec<Epoch>,
    counted: Arc<HashSet<OpId>>,
}

/// To look at a brain as if something had not happened, see [`crate::store::Store::read_as`].
#[derive(Debug, Clone)]
pub(crate) struct View {
    /// Nothing shuts out this one, or somebody through whom it was brought in.
    pub signer: DeviceId,
    /// The logs of these stop at the given changes.
    pub ends: BTreeMap<DeviceId, Heads>,
}

impl Membership {
    /// Work it out from changes that were taken in by rule 3.
    pub fn compute(genesis: &Genesis, logs: &Logs) -> Self {
        let mut graph = Graph::new(genesis);
        let mut in_order: BTreeMap<&DeviceId, Vec<&Entry>> = BTreeMap::new();
        let mut waiting = Waiting::new(logs.values().flatten(), |entry| &entry.op, |_| false);
        while let Some(entry) = waiting.next() {
            graph.add_entry(entry);
            waiting.is_here_now(&entry.id);
            in_order.entry(&entry.op.dev).or_default().push(entry);
        }
        Self::of(genesis, &graph, &in_order, None)
    }

    /// The same for changes that are in the graph already. In every log, a change comes after those
    /// that it names.
    pub(crate) fn of(
        genesis: &Genesis,
        graph: &Graph,
        logs: &BTreeMap<&DeviceId, Vec<&Entry>>,
        view: Option<&View>,
    ) -> Self {
        let rules = Rules::new(graph, view);
        let truth = rules.judge(&Set::default());
        let (members, kits) = rules.everybody(genesis, &truth);
        Self {
            members,
            kits,
            epochs: rules.vault_keys(genesis, &truth),
            counted: Arc::new(rules.counted(logs, &truth, view)),
        }
    }

    /// Whether a change counts, see rule 7. The state is made of these changes and of no others.
    pub fn counts(&self, change: &OpId) -> bool {
        self.counted.contains(change)
    }

    fn out(&self, signer: &DeviceId) -> Option<&[Out]> {
        let member = self.members.get(signer).map(|member| &member.out);
        let out = member.or_else(|| Some(&self.kits.get(signer)?.out));
        out.map(Vec::as_slice)
    }

    /// Whether this device or recovery kit belongs to the brain, see rule 8.
    pub fn belongs(&self, signer: &DeviceId) -> bool {
        self.out(signer).is_some_and(<[Out]>::is_empty)
    }

    /// Whether this one is known and does not belong to the brain.
    pub fn is_out(&self, signer: &DeviceId) -> bool {
        self.out(signer).is_some_and(|out| !out.is_empty())
    }

    /// Whether this one is out only because of cuts that don't count themselves. Then the person has
    /// to say who is right.
    pub fn is_contested(&self, signer: &DeviceId) -> bool {
        let first = self.out(signer).and_then(<[Out]>::first);
        first.is_some_and(|reason| !reason.by.counts)
    }

    /// The devices that belong to the brain.
    pub fn active(&self) -> impl Iterator<Item = (&DeviceId, &Member)> {
        self.members.iter().filter(|(_, m)| m.out.is_empty())
    }

    /// The recovery kits that belong to the brain.
    pub fn valid_kits(&self) -> impl Iterator<Item = (&DeviceId, &Kit)> {
        self.kits.iter().filter(|(_, kit)| kit.out.is_empty())
    }

    /// Everybody who gets vault keys, by [`PublicKey::id`]: all who belong to the brain.
    pub fn holders(&self) -> BTreeMap<DeviceId, &PublicKey> {
        let kits = self.valid_kits().map(|(_, kit)| &kit.key);
        let devices = self.active().map(|(_, member)| &member.key);
        kits.chain(devices).map(|key| (key.id(), key)).collect()
    }
}

/// What follows from rules 6 and 7.
struct Verdict {
    /// The changes about members that count.
    counts: Set,
    /// The cuts that were not taken back.
    holds: Set,
}

/// Reasons for being out: places in [`Reasons::order`], and who was shut out there.
type Against<'a> = BTreeMap<usize, &'a DeviceId>;

/// All changes about members, prepared so that the rules can be applied quickly.
struct Rules<'a> {
    graph: &'a Graph,
    /// Changes that are left out from this view, and those that do nothing because a kit has
    /// signed them.
    gone: Set,
    cuts: Set,
    /// What each change hits. Nothing if it is no cut.
    hits: Vec<Set>,
    /// The part of it that brings somebody in.
    hit_additions: Vec<Set>,
    /// All changes that bring somebody in.
    additions: Set,
    /// For each change, those that have it as one of their grounds.
    ground_of: Vec<Vec<usize>>,
    /// The ones among them that bring somebody in.
    brings_in: Vec<Vec<usize>>,
    /// The cuts that name somebody.
    named: BTreeMap<&'a DeviceId, Set>,
}

impl<'a> Rules<'a> {
    fn new(graph: &'a Graph, view: Option<&View>) -> Self {
        let count = graph.changes.len();
        let mut rules = Self {
            graph,
            gone: Set::default(),
            cuts: Set::default(),
            hits: (0..count).map(|number| graph.hits(number)).collect(),
            hit_additions: Vec::new(),
            additions: graph
                .signers
                .values()
                .flat_map(|s| s.added.iter().copied())
                .collect(),
            ground_of: vec![Vec::new(); count],
            brings_in: vec![Vec::new(); count],
            named: BTreeMap::new(),
        };
        let additions = rules.hits.iter().map(|hits| hits.and(&rules.additions));
        rules.hit_additions = additions.collect();
        for (number, change) in graph.changes.iter().enumerate() {
            for signer in graph.names(number) {
                rules.cuts.insert(number);
                rules.named.entry(signer).or_default().insert(number);
            }
            for ground in &change.grounds {
                rules.ground_of[*ground].push(number);
                if rules.additions.has(number) {
                    rules.brings_in[*ground].push(number);
                }
            }
            if change.is_by_kit && !change.entry.op.action.is_for_kits() {
                rules.gone.insert(number);
            }
        }
        if let Some(view) = view {
            let left_out = rules.left_out(view);
            rules.gone.add(&left_out);
            rules.cuts = rules.cuts.without(&rules.gone);
        }
        rules
    }

    /// The changes that don't exist in this view. Whoever was only brought in by one of them does not
    /// exist either.
    fn left_out(&self, view: &View) -> Set {
        let mut gone = self.graph.cuts_against(&view.signer);
        for (signer, heads) in &view.ends {
            let log = self.graph.signed_by(signer);
            gone.add(&log.without(&self.graph.along_log(heads)));
        }
        for (number, change) in self.graph.changes.iter().enumerate() {
            if !change.is_by_first && change.grounds.iter().all(|ground| gone.has(*ground)) {
                gone.insert(number);
            }
        }
        gone
    }

    /// Rules 6 and 7. In rule 7, some cuts can be `ignored`, as rule 9 asks for.
    ///
    /// Nothing counts at first, and every cut holds. Each change that counts can only take cuts back,
    /// and so make others count. So it is enough to look at every change once more whenever nothing
    /// hits it any more, or something that brings in its author has begun to count.
    fn judge(&self, ignored: &Set) -> Verdict {
        let changes = &self.graph.changes;
        let mut counts = Set::default();
        let mut holds = self.cuts.clone();
        // How many cuts hit a change, of those that hold and are not ignored.
        let mut hit_by = vec![0_usize; changes.len()];
        for cut in self.cuts.without(ignored).iter() {
            self.hits[cut].iter().for_each(|hit| hit_by[hit] += 1);
        }
        // For each cut, the changes that don't stand if everything is applied that rule 6 names.
        let mut fallen = vec![self.gone.clone(); changes.len()];
        let mut open: VecDeque<usize> = (0..changes.len()).collect();
        while let Some(number) = open.pop_front() {
            let change = &changes[number];
            let mut grounds = change.grounds.iter();
            let is_brought_in = change.is_by_first || grounds.any(|ground| counts.has(*ground));
            let is_void = hit_by[number] > 0 || self.gone.has(number);
            if !is_brought_in || is_void || counts.has(number) {
                continue;
            }
            counts.insert(number);
            open.extend(&self.ground_of[number]);
            if !self.cuts.has(number) {
                continue;
            }
            let known = if change.is_by_kit {
                holds.clone()
            } else {
                change.past.and(&holds)
            };
            for cut in known.iter() {
                if !self.takes_back(number, cut, &mut fallen[cut]) {
                    continue;
                }
                holds.remove(cut);
                if !ignored.has(cut) {
                    for hit in self.hits[cut].iter() {
                        hit_by[hit] -= 1;
                        if hit_by[hit] == 0 {
                            open.push_back(hit);
                        }
                    }
                }
            }
        }
        Verdict { counts, holds }
    }

    /// Rule 6: whether a cut does not stand any more if one more is applied. `fallen` are the changes
    /// that bring somebody in and don't stand already.
    fn takes_back(&self, by: usize, cut: usize, fallen: &mut Set) -> bool {
        if self.hits[by].has(cut) {
            return true;
        }
        let past = &self.graph.changes[cut].past;
        if !self.hit_additions[by].meets_apart_from(past, fallen) {
            return false;
        }
        let mut open = Set::default();
        fallen.add_both(&self.hit_additions[by], past, |number| {
            self.brings_in[number].iter().for_each(|n| open.insert(*n));
        });
        // A change has a higher number than its grounds. So in this order, one look is enough.
        let has_fallen = |number: usize, fallen: &Set| {
            let change = &self.graph.changes[number];
            !change.is_by_first && change.grounds.iter().all(|ground| fallen.has(*ground))
        };
        let mut place = 0;
        while let Some(number) = open.first_from(place) {
            place = number + 1;
            if past.has(number) && !fallen.has(number) && has_fallen(number, fallen) {
                fallen.insert(number);
                self.brings_in[number].iter().for_each(|n| open.insert(*n));
            }
        }
        has_fallen(cut, fallen)
    }

    /// Rule 8. Cuts that are `ignored` name nobody.
    fn belongs(&self, verdict: &Verdict, ignored: &Set, id: &DeviceId, signer: &Signer) -> bool {
        let mut added = signer.added.iter();
        let is_in = signer.is_first || added.any(|change| verdict.counts.has(*change));
        let named = self.named.get(id);
        is_in && named.is_none_or(|cuts| ignored.has_all(&cuts.and(&verdict.holds)))
    }

    fn event(&self, verdict: &Verdict, number: usize) -> Event {
        let Entry { id, op } = &self.graph.changes[number].entry;
        Event {
            change: Some(id.clone()),
            by: op.dev.clone(),
            at: op.at,
            counts: verdict.counts.has(number),
        }
    }

    /// What decides which one comes first: whether it counts, then its age. The id only makes sure
    /// that all computers choose the same.
    fn rank(&self, verdict: &Verdict, number: usize) -> (bool, i64, &'a OpId) {
        let Entry { id, op } = &self.graph.changes[number].entry;
        (!verdict.counts.has(number), op.at, id)
    }

    /// Everybody whom a change or the genesis record has brought in, and the reasons if they are out.
    fn everybody(
        &self,
        genesis: &Genesis,
        truth: &Verdict,
    ) -> (BTreeMap<DeviceId, Member>, BTreeMap<DeviceId, Kit>) {
        let reasons = Reasons::new(self, truth);
        let ignored = Set::default();
        let signers = self.graph.signers.iter();
        let is_in =
            |(id, signer): &(&'a DeviceId, &Signer)| self.belongs(truth, &ignored, id, signer);
        let inside: BTreeSet<&DeviceId> = signers.clone().filter(is_in).map(|(id, _)| id).collect();
        let (mut members, mut kits) = (BTreeMap::new(), BTreeMap::new());
        for (id, signer) in signers {
            let added = signer.added.iter().copied();
            let added = added.filter(|change| !self.gone.has(*change));
            let added = added.min_by_key(|change| self.rank(truth, *change));
            let event = match added {
                _ if signer.is_first => Event {
                    change: None,
                    by: genesis.device.id(),
                    at: genesis.at,
                    counts: true,
                },
                Some(change) => self.event(truth, change),
                None => continue,
            };
            let out = reasons.of(id, signer).into_iter().map(|(place, who)| {
                let by = self.event(truth, reasons.order[place]);
                Out {
                    who: who.clone(),
                    by_is_out: !inside.contains(&by.by),
                    by,
                }
            });
            let out: Vec<Out> = out.collect();
            debug_assert_eq!(out.is_empty(), inside.contains(id));
            let key = signer.key.clone();
            if signer.is_kit {
                let made = event;
                kits.insert(id.clone(), Kit { key, made, out });
                continue;
            }
            let action = added.map(|change| &self.graph.changes[change].entry.op.action);
            let name = match action {
                Some(Action::DeviceAdd { name, .. }) if !signer.is_first => name,
                _ => &genesis.name,
            };
            // Whoever signs it can write anything.
            let name = clean_computer_name(name);
            let added = event;
            members.insert(
                id.clone(),
                Member {
                    key,
                    name,
                    added,
                    out,
                },
            );
        }
        (members, kits)
    }

    /// Rule 9.
    fn vault_keys(&self, genesis: &Genesis, truth: &Verdict) -> Vec<Epoch> {
        let changes = self.graph.changes.iter().enumerate();
        let announced = changes.filter_map(|(number, change)| match &change.entry.op.action {
            Action::Epoch { key, proof } if truth.counts.has(number) => Some((number, key, proof)),
            _ => None,
        });
        let announced: Vec<(usize, &KeyId, &String)> = announced.collect();
        let numbers: Set = announced.iter().map(|(number, ..)| *number).collect();
        let mut epochs = Vec::new();
        for (number, key, proof) in announced {
            let past = &*self.graph.changes[number].past;
            let Entry { id, op } = &self.graph.changes[number].entry;
            let epoch = Epoch {
                key: key.clone(),
                by: op.dev.clone(),
                proof: Some(proof.clone()),
                at: op.at,
                is_clean: false,
            };
            // A key is newer than all others that its maker knew, whatever the clocks say.
            let age = (past.and(&numbers).iter().count(), op.at, id);
            epochs.push((age, past, epoch));
        }
        epochs.sort_by_key(|(age, ..)| *age);
        let first = Epoch {
            key: genesis.key.clone(),
            by: genesis.device.id(),
            proof: None,
            at: genesis.at,
            is_clean: false,
        };
        let had_seen_nothing = Set::default();
        let others = epochs.into_iter().map(|(_, past, epoch)| (past, epoch));
        let mut epochs = vec![(&had_seen_nothing, first)];
        epochs.extend(others);
        let mut check = CleanCheck::new(self, truth);
        for (past, epoch) in epochs.iter_mut().rev().take(NEWEST_KEYS) {
            epoch.is_clean = check.is_clean(past);
        }
        let mut epochs: Vec<Epoch> = epochs.into_iter().map(|(_, epoch)| epoch).collect();
        // If a key was announced several times, all of the announcements have to pass.
        let doubtful = epochs.iter().filter(|epoch| !epoch.is_clean);
        let doubtful: BTreeSet<KeyId> = doubtful.map(|epoch| epoch.key.clone()).collect();
        for epoch in &mut epochs {
            epoch.is_clean = !doubtful.contains(&epoch.key);
        }
        epochs
    }

    /// Rule 7 for all changes, also for contents.
    fn counted(
        &self,
        logs: &BTreeMap<&DeviceId, Vec<&Entry>>,
        truth: &Verdict,
        view: Option<&View>,
    ) -> HashSet<OpId> {
        let mut counted = HashSet::new();
        for (signer, log) in logs {
            let Some(author) = self.graph.signers.get(*signer) else {
                continue;
            };
            let cuts = self.named.get(*signer).map(|cuts| cuts.and(&truth.holds));
            let cuts = cuts.unwrap_or_default();
            let cuts = cuts.iter().filter_map(|cut| self.graph.last(cut, signer));
            let end = view.and_then(|view| view.ends.get(*signer));
            let cuts: Vec<&Heads> = cuts.chain(end).collect();
            let left = (!cuts.is_empty()).then(|| left_by_all(log, &cuts));
            // By rule 3, one of these is in the past of every change of this author.
            let added = &author.added;
            let is_sure = author.is_first || added.iter().all(|a| truth.counts.has(*a));
            let is_brought_in = |id: &OpId| {
                let past = self.graph.past(id);
                let mut added = added.iter().filter(|a| truth.counts.has(**a));
                is_sure || past.is_some_and(|past| added.any(|a| past.has(*a)))
            };
            let counts = log.iter().filter(|entry| {
                if entry.op.action.is_membership() {
                    let number = self.graph.number(&entry.id);
                    return number.is_some_and(|number| truth.counts.has(number));
                }
                let is_left = left.as_ref().is_none_or(|left| left.contains(&entry.id));
                !author.is_kit && is_left && is_brought_in(&entry.id)
            });
            counted.extend(counts.map(|entry| entry.id.clone()));
        }
        counted
    }
}

/// Finds out why somebody is out, see rule 8.
struct Reasons<'a> {
    rules: &'a Rules<'a>,
    truth: &'a Verdict,
    /// All cuts that hold. First those that count, then the oldest.
    order: Vec<usize>,
    /// For each change that brings somebody in, the cuts that hit it, or a change through which its
    /// author was brought in.
    against: Vec<Against<'a>>,
}

impl<'a> Reasons<'a> {
    fn new(rules: &'a Rules<'a>, truth: &'a Verdict) -> Self {
        let mut order: Vec<usize> = truth.holds.iter().collect();
        order.sort_by_key(|cut| rules.rank(truth, *cut));
        let mut reasons = Self {
            rules,
            truth,
            order,
            against: Vec::new(),
        };
        for (number, change) in rules.graph.changes.iter().enumerate() {
            let against = if rules.additions.has(number) {
                let near = reasons.pick(&change.entry.op.dev, |cut| rules.hits[cut].has(number));
                reasons.join(near, &change.grounds)
            } else {
                Against::new()
            };
            reasons.against.push(against);
        }
        reasons
    }

    /// The first ones of some cuts, all of which have shut out the same one.
    fn pick(&self, who: &'a DeviceId, is_one: impl Fn(usize) -> bool) -> Against<'a> {
        let cuts = self.order.iter().enumerate();
        let cuts = cuts.filter(|(_, cut)| is_one(**cut));
        cuts.take(MAX_REASONS)
            .map(|(place, _)| (place, who))
            .collect()
    }

    /// Put in what is against some changes that bring somebody in, as far as these exist in this view.
    fn join(&self, mut near: Against<'a>, additions: &[usize]) -> Against<'a> {
        let mut far = Against::new();
        let additions = additions
            .iter()
            .filter(|number| !self.rules.gone.has(**number));
        for (place, who) in additions.flat_map(|number| &self.against[*number]) {
            // If there are several, all computers have to choose the same.
            let known = far.entry(*place).or_insert(who);
            *known = (*known).min(who);
        }
        for (place, who) in far {
            near.entry(place).or_insert(who);
        }
        while near.len() > MAX_REASONS {
            near.pop_last();
        }
        near
    }

    fn of(&self, id: &'a DeviceId, signer: &Signer) -> Against<'a> {
        let named = self.rules.named.get(id);
        let near = self.pick(id, |cut| named.is_some_and(|cuts| cuts.has(cut)));
        let is_in = |change: &usize| self.truth.counts.has(*change);
        match signer.is_first || signer.added.iter().any(is_in) {
            true => near,
            false => self.join(near, &signer.added),
        }
    }
}

/// Finds out whether a vault key is clean, see rule 9.
///
/// To work out the rules once more takes a while, and there can be many keys. But the more cuts the
/// announcement of a key has not seen, the more of those who are out would have belonged then. So
/// the result for one set of cuts often says enough about another.
struct CleanCheck<'a> {
    rules: &'a Rules<'a>,
    truth: &'a Verdict,
    out: Vec<(&'a DeviceId, &'a Signer)>,
    /// If no cut that holds had been seen.
    most: Option<Verdict>,
    done: Vec<(Set, bool)>,
}

impl<'a> CleanCheck<'a> {
    fn new(rules: &'a Rules<'a>, truth: &'a Verdict) -> Self {
        let signers = rules.graph.signers.iter();
        let is_out = |(id, signer): &(&DeviceId, &Signer)| {
            !rules.belongs(truth, &Set::default(), id, signer)
        };
        Self {
            rules,
            truth,
            out: signers.filter(is_out).collect(),
            most: None,
            done: Vec::new(),
        }
    }

    /// Whether nobody who is out can have got a key from somebody who had seen only this.
    fn is_clean(&mut self, past: &Set) -> bool {
        let unseen = self.truth.holds.without(past);
        if unseen.is_empty() || self.out.is_empty() {
            return true;
        }
        let known = self.done.iter().find(|(other, is_clean)| match is_clean {
            true => other.has_all(&unseen),
            false => unseen.has_all(other),
        });
        if let Some((_, is_clean)) = known {
            return *is_clean;
        }
        let is_clean = self.look(&unseen);
        self.done.push((unseen, is_clean));
        is_clean
    }

    fn look(&mut self, unseen: &Set) -> bool {
        let (rules, out) = (self.rules, &self.out);
        let is_somebody_in = |verdict: &Verdict| {
            let mut out = out.iter();
            out.any(|(id, signer)| rules.belongs(verdict, unseen, id, signer))
        };
        // Without these cuts, at least that much counts that counts in truth, and at most what would
        // count if nobody had seen any of them.
        if is_somebody_in(self.truth) {
            return false;
        }
        let most = &self.truth.holds;
        let most = self.most.get_or_insert_with(|| rules.judge(most));
        !is_somebody_in(most) || !is_somebody_in(&rules.judge(unseen))
    }
}
