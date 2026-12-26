//! Computes what the brain looks like from the set of signed changes.
//!
//! Everything here is a pure function: the same changes give the same result on every device, no
//! matter in which order they arrived. Nothing is written back.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::sync::Arc;

use crate::body::{Author, Body, merge};
use crate::ids::{ChatId, DeviceId, Digest, ItemId, KeyId, OpId};
use crate::keys::PublicKey;
use crate::op::{Action, Genesis, Kind, Op};

/// A change whose signature was checked.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: OpId,
    pub op: Op,
}

/// All changes by device. The numbers of each device run from 1 without a gap.
pub type Logs = BTreeMap<DeviceId, Vec<Entry>>;

/// A device that belongs, or belonged, to the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub key: PublicKey,
    pub name: String,
    pub added: i64,
    /// Set when the device was removed: its later changes don't count.
    pub cut: Option<u64>,
}

/// A vault key that a device announced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Epoch {
    pub key: KeyId,
    /// The device that made it.
    pub by: DeviceId,
    /// Shows that this device really has the key, see [`crate::keys::VaultKey::proof`]. The first
    /// key has none, because the first record of the brain names it.
    pub proof: Option<String>,
    pub at: i64,
    /// Nobody who does not belong to the brain any more ever got it: whoever made it knew about
    /// every removal and every replaced kit. All others only pass the key on when they know about
    /// everything that its maker knew.
    pub is_clean: bool,
}

/// From which change on a device or a kit does not count any more.
struct Cut<'a> {
    /// The last change that counts.
    last: u64,
    /// The change that says so.
    by: &'a Op,
}

/// Who belongs to the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    pub members: BTreeMap<DeviceId, Member>,
    /// The recovery kit that is valid now.
    pub recovery: PublicKey,
    pub recovery_id: DeviceId,
    /// Recovery kits that were replaced, and the last of their changes that counts.
    pub old_kits: BTreeMap<DeviceId, u64>,
    /// All vault keys that were ever announced, the newest last. [`crate::ring::Ring::current`]
    /// says which one encrypts new files.
    pub epochs: Vec<Epoch>,
}

impl Membership {
    fn start(genesis: &Genesis) -> Self {
        let device = genesis.device.id();
        let recovery_id = genesis.recovery.id();
        Self {
            members: BTreeMap::from([(
                device.clone(),
                Member {
                    key: genesis.device.clone(),
                    name: genesis.name.clone(),
                    added: genesis.at,
                    cut: None,
                },
            )]),
            epochs: vec![Epoch {
                key: genesis.key.clone(),
                by: device,
                proof: None,
                at: genesis.at,
                is_clean: true,
            }],
            recovery: genesis.recovery.clone(),
            recovery_id,
            old_kits: BTreeMap::new(),
        }
    }

    /// Work out the members.
    ///
    /// Removing a device also cancels what it did after the cut, for example adding a further
    /// device. So whenever a new cut is found, everything is computed again with that cut. A cut
    /// is never taken back, so this ends. Replacing the recovery kit cuts the old kit in the same
    /// way, at what the author of the change had seen from it.
    pub fn compute(genesis: &Genesis, logs: &Logs) -> Self {
        let ops: Vec<&Entry> = logs
            .values()
            .flatten()
            .filter(|e| e.op.action.is_membership())
            .collect();
        let mut recoveries = BTreeSet::from([genesis.recovery.id()]);
        for entry in &ops {
            if let Action::RecoverySet { key, .. } = &entry.op.action {
                recoveries.insert(key.id());
            }
        }
        let order = in_order(&ops, &recoveries);
        let mut cuts: BTreeMap<DeviceId, Cut> = BTreeMap::new();
        loop {
            match Self::pass(genesis, &order, &cuts) {
                Ok(mut result) => {
                    for (device, cut) in cuts {
                        match result.members.get_mut(&device) {
                            Some(member) => member.cut = Some(cut.last),
                            None => {
                                result.old_kits.insert(device, cut.last);
                            }
                        }
                    }
                    return result;
                }
                Err((device, cut)) => {
                    cuts.insert(device, cut);
                }
            }
        }
    }

    /// One pass over the changes. Stops with the first cut that is not known yet.
    fn pass<'a>(
        genesis: &Genesis,
        order: &[&'a Entry],
        cuts: &BTreeMap<DeviceId, Cut>,
    ) -> Result<Self, (DeviceId, Cut<'a>)> {
        let mut state = Self::start(genesis);
        for epoch in &mut state.epochs {
            epoch.is_clean = cuts.is_empty();
        }
        for entry in order {
            let op = &entry.op;
            let is_recovery = op.dev == state.recovery_id;
            let is_member = state.members.contains_key(&op.dev);
            let is_cut = cuts.get(&op.dev).is_some_and(|cut| op.seq > cut.last);
            if !(is_recovery || is_member) || is_cut {
                continue;
            }
            match &op.action {
                Action::DeviceAdd { key, name } => {
                    let id = key.id();
                    if key.is_valid() && id != state.recovery_id {
                        // A removed device never comes back under the same id.
                        state.members.entry(id).or_insert(Member {
                            key: key.clone(),
                            name: name.clone(),
                            added: op.at,
                            cut: None,
                        });
                    }
                }
                Action::DeviceRemove { device, last } => {
                    if state.members.contains_key(device)
                        && cuts.get(device).is_none_or(|cut| *last < cut.last)
                    {
                        return Err((
                            device.clone(),
                            Cut {
                                last: *last,
                                by: op,
                            },
                        ));
                    }
                }
                Action::RecoverySet { key, .. } => {
                    let new = key.id();
                    let usable = key.is_valid()
                        && new != state.recovery_id
                        && !state.members.contains_key(&new)
                        && !cuts.contains_key(&new);
                    if usable {
                        let old = state.recovery_id.clone();
                        let seen = if op.dev == old {
                            op.seq
                        } else {
                            op.seen.get(&old).copied().unwrap_or(0)
                        };
                        if cuts.get(&old).is_none_or(|cut| seen < cut.last) {
                            return Err((old, Cut { last: seen, by: op }));
                        }
                        state.recovery_id = new;
                        state.recovery = key.clone();
                    }
                }
                Action::Epoch { key, proof } => state.epochs.push(Epoch {
                    key: key.clone(),
                    by: op.dev.clone(),
                    proof: Some(proof.clone()),
                    at: op.at,
                    is_clean: cuts.values().all(|cut| comes_before(cut.by, op)),
                }),
                _ => {}
            }
        }
        Ok(state)
    }

    /// Whether a change of this device with this number counts.
    pub fn accepts(&self, device: &DeviceId, seq: u64) -> bool {
        self.members
            .get(device)
            .is_some_and(|m| m.cut.is_none_or(|cut| seq <= cut))
    }

    /// The last change that counts of a removed device or a replaced recovery kit.
    pub fn cut(&self, id: &DeviceId) -> Option<u64> {
        match self.members.get(id) {
            Some(member) => member.cut,
            None => self.old_kits.get(id).copied(),
        }
    }

    /// Everyone who must not get new vault keys any more.
    pub fn gone(&self) -> BTreeSet<DeviceId> {
        let removed = self.members.iter().filter(|(_, m)| m.cut.is_some());
        removed
            .map(|(id, _)| id)
            .chain(self.old_kits.keys())
            .cloned()
            .collect()
    }

    /// Devices that still belong to the brain.
    pub fn active(&self) -> impl Iterator<Item = (&DeviceId, &Member)> {
        self.members.iter().filter(|(_, m)| m.cut.is_none())
    }

    /// Everyone who should be able to open new files: all active devices and the recovery kit.
    pub fn holders(&self) -> BTreeMap<DeviceId, &PublicKey> {
        self.active()
            .map(|(id, m)| (id.clone(), &m.key))
            .chain([(self.recovery_id.clone(), &self.recovery)])
            .collect()
    }
}

/// Whether the author of `b` had seen `a`.
fn comes_before(a: &Op, b: &Op) -> bool {
    if a.dev == b.dev {
        a.seq < b.seq
    } else {
        b.seen.get(&a.dev).is_some_and(|seen| a.seq <= *seen)
    }
}

/// Sort so that a change comes after everything its author had seen. Between changes made at the
/// same time, those signed with a recovery kit come first, then the clock decides, then the id.
fn in_order<'a>(ops: &[&'a Entry], recoveries: &BTreeSet<DeviceId>) -> Vec<&'a Entry> {
    let followers = ops
        .iter()
        .map(|a| {
            (0..ops.len())
                .filter(|b| comes_before(&a.op, &ops[*b].op))
                .collect()
        })
        .collect::<Vec<Vec<usize>>>();
    sort_graph(&followers, |i| {
        let entry = ops[i];
        (
            !recoveries.contains(&entry.op.dev),
            entry.op.at,
            entry.id.clone(),
        )
    })
    .into_iter()
    .map(|i| ops[i])
    .collect()
}

/// Topological sort with a fixed order between independent nodes. Nodes on a cycle, which honest
/// devices never make, are left out.
fn sort_graph<K: Ord>(followers: &[Vec<usize>], key: impl Fn(usize) -> K) -> Vec<usize> {
    let mut open = vec![0_usize; followers.len()];
    for next in followers.iter().flatten() {
        open[*next] += 1;
    }
    let mut ready: BinaryHeap<Reverse<(K, usize)>> = (0..followers.len())
        .filter(|i| open[*i] == 0)
        .map(|i| Reverse((key(i), i)))
        .collect();
    let mut order = Vec::with_capacity(followers.len());
    while let Some(Reverse((_, i))) = ready.pop() {
        order.push(i);
        for next in &followers[i] {
            open[*next] -= 1;
            if open[*next] == 0 {
                ready.push(Reverse((key(*next), *next)));
            }
        }
    }
    order
}

/// One version of an item.
#[derive(Debug, Clone)]
pub struct Version {
    pub op: OpId,
    pub dev: DeviceId,
    pub at: i64,
    /// Positions of the versions this one replaces, always smaller than its own.
    pub parents: Vec<usize>,
    /// `None` if this version is a deletion.
    pub body: Option<Digest>,
    /// Who deleted it, if this version is a deletion.
    pub deleted_by: Option<Author>,
    /// Waits for the person: not approved and not rejected yet.
    pub waiting: bool,
    pub rejected: bool,
}

impl Version {
    /// Whether agents may see this version.
    fn counts(&self) -> bool {
        !self.waiting && !self.rejected
    }
}

/// One item with all its versions.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: ItemId,
    pub kind: Kind,
    /// Older versions first.
    pub versions: Vec<Version>,
    /// Erased for good.
    pub forgotten: bool,
}

/// What an item looks like now.
#[derive(Debug, Clone)]
pub struct Current {
    pub body: Arc<Body>,
    /// The versions this content stands for. A new version must name them as its parents.
    pub heads: Vec<OpId>,
    pub at: i64,
    pub dev: DeviceId,
    /// Versions that were made at the same time and don't fit together. The newest one is shown.
    /// Empty if there is nothing to decide.
    pub conflict: Vec<OpId>,
}

/// Gives access to stored contents.
pub trait Contents {
    fn body(&self, digest: &Digest) -> Option<Arc<Body>>;
}

impl Item {
    /// Versions for which `good` holds and that have no later version for which it holds.
    fn heads(&self, good: impl Fn(&Version) -> bool) -> Vec<usize> {
        let mut covered = vec![false; self.versions.len()];
        let mut heads = Vec::new();
        for (i, version) in self.versions.iter().enumerate().rev() {
            let is_good = good(version);
            if is_good && !covered[i] {
                heads.push(i);
            }
            if is_good || covered[i] {
                for parent in &version.parents {
                    covered[*parent] = true;
                }
            }
        }
        heads.sort_by_key(|i| (self.versions[*i].at, self.versions[*i].op.clone()));
        heads
    }

    /// The version or versions that a change made now would replace.
    pub fn tips(&self) -> Vec<OpId> {
        self.heads(Version::counts)
            .into_iter()
            .map(|i| self.versions[i].op.clone())
            .collect()
    }

    /// Versions that wait for the person. If several follow each other, only the last one.
    pub fn waiting(&self) -> Vec<&Version> {
        if self.forgotten {
            return Vec::new();
        }
        self.heads(|v| !v.rejected)
            .into_iter()
            .map(|i| &self.versions[i])
            .filter(|v| v.waiting)
            .collect()
    }

    /// What agents and people see. `None` if the item is deleted, erased, only waiting, or if its
    /// content has not arrived yet.
    pub fn current(&self, contents: &impl Contents) -> Option<Current> {
        self.content_of(self.heads(Version::counts), contents)
    }

    /// The content that some versions stood for together, for example an earlier state.
    pub fn content_at(&self, versions: &[OpId], contents: &impl Contents) -> Option<Current> {
        let place = |op: &OpId| self.versions.iter().position(|v| v.op == *op);
        let mut tips: Vec<usize> = versions.iter().filter_map(place).collect();
        tips.sort_by_key(|i| (self.versions[*i].at, self.versions[*i].op.clone()));
        self.content_of(tips, contents)
    }

    fn content_of(&self, tips: Vec<usize>, contents: &impl Contents) -> Option<Current> {
        if self.forgotten {
            return None;
        }
        // An edit wins over a deletion made at the same time.
        let live: Vec<(usize, Arc<Body>)> = tips
            .iter()
            .filter_map(|i| Some((*i, contents.body(self.versions[*i].body.as_ref()?)?)))
            .collect();
        let (last, newest) = live.last()?;
        let mut result = Current {
            body: newest.clone(),
            heads: tips.iter().map(|i| self.versions[*i].op.clone()).collect(),
            at: self.versions[*last].at,
            dev: self.versions[*last].dev.clone(),
            conflict: Vec::new(),
        };
        if live.len() > 1 {
            match self.merge(&live, contents) {
                Some(body) => result.body = Arc::new(body),
                None => {
                    result.conflict = live
                        .iter()
                        .map(|(i, _)| self.versions[*i].op.clone())
                        .collect();
                }
            }
        }
        Some(result)
    }

    /// Merge several versions into one. `None` if they don't fit together, or if this kind of
    /// item must not be merged without the person.
    fn merge(&self, live: &[(usize, Arc<Body>)], contents: &impl Contents) -> Option<Body> {
        let ((first, body), rest) = live.split_first()?;
        if rest.iter().all(|(_, other)| other.same_content(body)) {
            return Some(Body::clone(&live.last()?.1));
        }
        if self.kind.needs_approval() {
            return None;
        }
        let mut merged = Body::clone(body);
        let mut known = self.ancestors(*first);
        for (i, body) in rest {
            let own = self.ancestors(*i);
            // The latest version that both sides come from.
            let base = known
                .iter()
                .filter(|v| own.contains(v))
                .max()
                .and_then(|v| contents.body(self.versions[*v].body.as_ref()?))?;
            let (result, clean) = merge(self.kind, &base, &merged, body);
            if !clean {
                return None;
            }
            merged = result;
            known.extend(own);
        }
        Some(merged)
    }

    /// A version and everything before it, as positions.
    fn ancestors(&self, start: usize) -> BTreeSet<usize> {
        let mut found = BTreeSet::from([start]);
        let mut open = vec![start];
        while let Some(i) = open.pop() {
            for parent in &self.versions[i].parents {
                if found.insert(*parent) {
                    open.push(*parent);
                }
            }
        }
        found
    }

    /// Everything that a version is built on, itself included.
    pub fn before(&self, op: &OpId) -> BTreeSet<OpId> {
        let start = self.versions.iter().position(|v| v.op == *op);
        start
            .map(|i| self.ancestors(i))
            .unwrap_or_default()
            .into_iter()
            .map(|i| self.versions[i].op.clone())
            .collect()
    }

    /// What was in use just before a version was made. Versions that wait for the person, or that
    /// the person refused, never were in use.
    pub fn content_before(&self, version: &Version, contents: &impl Contents) -> Option<Arc<Body>> {
        let heads = match version.parents[..] {
            [parent] if self.versions[parent].counts() => vec![parent],
            _ => {
                let mut earlier = self.before(&version.op);
                earlier.remove(&version.op);
                self.heads(|v| v.counts() && earlier.contains(&v.op))
            }
        };
        self.content_of(heads, contents).map(|c| c.body)
    }

    /// A waiting version and the older waiting ones that it took the place of. Whoever says no to
    /// it does not want to be asked about those either.
    pub fn proposals(&self, op: &OpId) -> Vec<OpId> {
        let chain = self.before(op);
        let waiting = self.versions.iter().filter(|v| v.waiting);
        waiting
            .filter(|v| chain.contains(&v.op))
            .map(|v| v.op.clone())
            .collect()
    }

    /// The content as it would be if some versions had never been made.
    pub fn current_without(
        &self,
        contents: &impl Contents,
        without: &BTreeSet<OpId>,
    ) -> Option<Arc<Body>> {
        let heads = self.heads(|v| v.counts() && !without.contains(&v.op));
        let last = heads.last().map(|i| &self.versions[*i])?;
        contents.body(last.body.as_ref()?)
    }

    pub fn version(&self, op: &OpId) -> Option<&Version> {
        self.versions.iter().find(|v| v.op == *op)
    }
}

/// The whole brain.
#[derive(Debug, Clone)]
pub struct State {
    pub membership: Membership,
    pub items: BTreeMap<ItemId, Item>,
    pub forgotten_chats: BTreeSet<ChatId>,
    /// Contents that must not be kept anywhere.
    pub erased: BTreeSet<Digest>,
    /// There are changes that only a newer Mytopus understands.
    pub newer: bool,
}

/// How approvals from other devices are treated.
#[derive(Debug, Clone, Default)]
pub struct Trust {
    /// If set, only approvals made on this device count.
    pub only: Option<DeviceId>,
}

impl State {
    pub fn compute(genesis: &Genesis, logs: &Logs, trust: &Trust) -> Self {
        struct Node<'a> {
            entry: &'a Entry,
            kind: Kind,
            parents: &'a [OpId],
            body: Option<&'a Digest>,
            deleted_by: Option<&'a Author>,
            must_wait: bool,
        }
        let membership = Membership::compute(genesis, logs);
        let mut nodes: BTreeMap<&ItemId, Vec<Node>> = BTreeMap::new();
        let mut forgotten: BTreeSet<&ItemId> = BTreeSet::new();
        let mut forgotten_chats = BTreeSet::new();
        let mut erased: BTreeSet<Digest> = BTreeSet::new();
        // The person's latest decision about each version.
        let mut decisions: HashMap<&OpId, (i64, &OpId, bool)> = HashMap::new();
        let mut newer = false;
        let counted = logs
            .values()
            .flatten()
            .filter(|e| membership.accepts(&e.op.dev, e.op.seq));
        for entry in counted {
            let trusted = trust.only.as_ref().is_none_or(|dev| *dev == entry.op.dev);
            match &entry.op.action {
                Action::Put {
                    item,
                    kind,
                    parents,
                    body,
                    ok,
                    hold,
                } => nodes.entry(item).or_default().push(Node {
                    entry,
                    kind: *kind,
                    parents,
                    body: Some(body),
                    deleted_by: None,
                    must_wait: (*hold || kind.needs_approval()) && !(*ok && trusted),
                }),
                Action::Delete {
                    item,
                    kind,
                    parents,
                    by,
                } => nodes.entry(item).or_default().push(Node {
                    entry,
                    kind: *kind,
                    parents,
                    body: None,
                    deleted_by: Some(by),
                    must_wait: false,
                }),
                Action::Forget { item, blobs } => {
                    forgotten.insert(item);
                    erased.extend(blobs.iter().cloned());
                }
                Action::ForgetChat { chat } => {
                    forgotten_chats.insert(chat.clone());
                }
                Action::Approve { op, .. } | Action::Reject { op, .. } if trusted => {
                    let yes = matches!(entry.op.action, Action::Approve { .. });
                    let decision = (entry.op.at, &entry.id, yes);
                    let known = decisions.entry(op).or_insert(decision);
                    *known = (*known).max(decision);
                }
                Action::Unknown => newer = true,
                _ => {}
            }
        }

        let mut items = BTreeMap::new();
        for (id, mut nodes) in nodes {
            let is_forgotten = forgotten.contains(id);
            if is_forgotten {
                erased.extend(nodes.iter().filter_map(|n| n.body.cloned()));
            }
            // An item keeps the kind it was made with. Otherwise a fact, which needs no approval,
            // could turn into a skill.
            let Some(kind) = nodes
                .iter()
                .min_by_key(|n| (!n.parents.is_empty(), n.entry.op.at, &n.entry.id))
                .map(|n| n.kind)
            else {
                continue;
            };
            newer |= kind == Kind::Unknown;
            nodes.retain(|n| n.kind == kind);
            let position: HashMap<&OpId, usize> = nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (&n.entry.id, i))
                .collect();
            let mut followers = vec![Vec::new(); nodes.len()];
            for (i, node) in nodes.iter().enumerate() {
                for parent in BTreeSet::from_iter(node.parents) {
                    if let Some(parent) = position.get(parent) {
                        followers[*parent].push(i);
                    }
                }
            }
            let order = sort_graph(&followers, |i| (nodes[i].entry.op.at, &nodes[i].entry.id));
            let mut place = vec![None; nodes.len()];
            let mut versions: Vec<Version> = Vec::with_capacity(order.len());
            for i in order {
                let node = &nodes[i];
                let decision = decisions.get(&node.entry.id).map(|d| d.2);
                // Parents come first in this order, so their places are already known.
                let parents: BTreeSet<usize> = node
                    .parents
                    .iter()
                    .filter_map(|p| place[*position.get(p)?])
                    .collect();
                place[i] = Some(versions.len());
                versions.push(Version {
                    op: node.entry.id.clone(),
                    dev: node.entry.op.dev.clone(),
                    at: node.entry.op.at,
                    parents: parents.into_iter().collect(),
                    body: node.body.cloned(),
                    deleted_by: node.deleted_by.cloned(),
                    waiting: node.must_wait && decision.is_none(),
                    rejected: decision == Some(false),
                });
            }
            items.insert(
                id.clone(),
                Item {
                    id: id.clone(),
                    kind,
                    versions,
                    forgotten: is_forgotten,
                },
            );
        }
        for id in forgotten {
            if let Some(item) = items.get_mut(id) {
                item.forgotten = true;
            }
        }
        Self {
            membership,
            items,
            forgotten_chats,
            erased,
            newer,
        }
    }
}
