//! Computes what the brain looks like from the set of signed changes.
//!
//! Everything here is a pure function: the same changes give the same result on every device, no
//! matter in which order they arrived. Nothing is written back.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::sync::Arc;

use crate::body::{Author, Body, merge};
use crate::ids::{ChatId, DeviceId, Digest, ItemId, OpId};
use crate::membership::Membership;
use crate::op::{Action, Genesis, Kind, Op};

/// A change whose signature was checked.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: OpId,
    pub op: Op,
}

/// All changes by the device or recovery kit that signed them. A change comes after those of the same
/// signer that it names.
pub type Logs = BTreeMap<DeviceId, Vec<Entry>>;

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
    /// Items about which somebody who is contested has said something that does not count, and
    /// nobody who belongs has changed them since. No agent gets them until the person has decided.
    /// Otherwise somebody with a stolen computer could bring back what was deleted because of them.
    /// For areas, these are also the settings that do not count.
    pub disputed: BTreeMap<ItemId, BTreeSet<Digest>>,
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
        Self::of(Membership::compute(genesis, logs), logs, trust)
    }

    /// The state if this is what the changes say about the members.
    pub(crate) fn of(membership: Membership, logs: &Logs, trust: &Trust) -> Self {
        struct Node<'a> {
            entry: &'a Entry,
            kind: Kind,
            parents: &'a [OpId],
            body: Option<&'a Digest>,
            deleted_by: Option<&'a Author>,
            must_wait: bool,
        }
        let mut nodes: BTreeMap<&ItemId, Vec<Node>> = BTreeMap::new();
        let mut forgotten: BTreeSet<&ItemId> = BTreeSet::new();
        let mut forgotten_chats = BTreeSet::new();
        let mut erased: BTreeSet<Digest> = BTreeSet::new();
        // The person's latest decision about each version.
        let mut decisions: HashMap<&OpId, (i64, &OpId, bool)> = HashMap::new();
        let mut newer = false;
        let entries = logs.values().flatten();
        let counted = entries.filter(|entry| membership.counts(&entry.id));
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
        let disputed = disputed_in(&membership, logs);
        Self {
            membership,
            items,
            forgotten_chats,
            erased,
            disputed,
            newer,
        }
    }
}

/// See [`State::disputed`].
fn disputed_in(membership: &Membership, logs: &Logs) -> BTreeMap<ItemId, BTreeSet<Digest>> {
    let mut disputed: BTreeMap<ItemId, BTreeSet<Digest>> = BTreeMap::new();
    // What a kit signs about contents does nothing, whether it is contested or not.
    let contested = logs.iter().filter(|(id, _)| membership.is_contested(id));
    let contested = contested.filter(|(id, _)| !membership.kits.contains_key(*id));
    let void = contested.flat_map(|(_, log)| log);
    let void = void.filter(|entry| !membership.counts(&entry.id));
    let void: HashMap<&OpId, &Action> = void.map(|e| (&e.id, &e.op.action)).collect();
    if void.is_empty() {
        return disputed;
    }
    let counted = logs.values().flatten();
    let counted = counted.filter(|entry| membership.counts(&entry.id));
    let mut open: Vec<&OpId> = counted.flat_map(|e| e.op.action.replaces()).collect();
    let mut replaced: BTreeSet<&OpId> = BTreeSet::new();
    while let Some(op) = open.pop() {
        if let Some(action) = void.get(op)
            && replaced.insert(op)
        {
            open.extend(action.replaces());
        }
    }
    for (op, action) in void {
        let Some(item) = action.item().filter(|_| !replaced.contains(op)) else {
            continue;
        };
        let settings = disputed.entry(item.clone()).or_default();
        if let Action::Put {
            kind: Kind::Space,
            body,
            ..
        } = action
        {
            settings.insert(body.clone());
        }
    }
    disputed
}
