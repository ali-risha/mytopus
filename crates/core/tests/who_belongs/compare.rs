//! Compares the real code with the reference, and with slow copies of some functions of `Store`
//! that were written from their comments.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Display};

use mytopus_core::ids::DeviceId;
use mytopus_core::membership::{Event, MAX_REASONS, Membership, Out};
use mytopus_core::op::Action;
use mytopus_core::store::Store;

use super::real::{Real, key_with, start, vault_key};
use super::reference::{Act, Brain, FIRST_DEVICE, FIRST_KEY, FIRST_KIT, Signer};
use super::set::Set;

pub type Check = Result<(), String>;

pub fn same<T: PartialEq + Debug>(what: impl Display, real: T, expected: T) -> Check {
    match real == expected {
        true => Ok(()),
        false => Err(format!("{what}: {real:?} instead of {expected:?}")),
    }
}

/// Work everything out with the real code, and compare it.
pub fn same_result(real: &Real, arrived: Set) -> Check {
    let brain = Brain::of(&real.history, arrived);
    let logs = real.logs(brain.here());
    let membership = Membership::compute(&start().genesis, &logs);
    same_members(real, &brain, &membership)
}

/// Compare who belongs and why not, what counts, and which vault keys are clean.
pub fn same_members(real: &Real, brain: &Brain, membership: &Membership) -> Check {
    for signer in real.history.signers() {
        let name = real.history.signer_name(signer);
        same_reasons(real, brain, membership, signer).map_err(|e| format!("{name}: {e}"))?;
    }
    same_members_without_reasons(real, brain, membership)
}

pub fn same_members_without_reasons(real: &Real, brain: &Brain, membership: &Membership) -> Check {
    let history = &real.history;
    let known = history.signers().filter(|s| brain.knows(*s)).count();
    let listed = membership.members.len() + membership.kits.len();
    same("how many are known", listed, known)?;
    for signer in history.signers() {
        same_signer(real, brain, membership, signer)
            .map_err(|problem| format!("{}: {problem}", history.signer_name(signer)))?;
    }
    let counts = |change: &usize| membership.counts(&real.op_id(*change));
    let counting: Set = history.all().iter().filter(counts).collect();
    same("what counts", counting, brain.counting())?;
    let belong = history.signers().filter(|s| brain.belongs(*s));
    let holders = belong.map(|s| real.holder(s).public.id());
    let given: BTreeSet<DeviceId> = membership.holders().into_keys().collect();
    same("who gets keys", given, holders.collect())?;
    same_keys(real, brain, membership)
}

/// What the real code says about somebody, if it knows them.
fn find<'a>(real: &Real, all: &'a Membership, signer: Signer) -> Option<(&'a Event, &'a [Out])> {
    let id = real.id(signer);
    let member = all.members.get(id).map(|m| (&m.added, &m.out[..]));
    let kit = all.kits.get(id).map(|kit| (&kit.made, &kit.out[..]));
    if real.history.is_kit(signer) {
        kit
    } else {
        member
    }
}

fn same_signer(real: &Real, brain: &Brain, membership: &Membership, signer: Signer) -> Check {
    let id = real.id(signer);
    let found = find(real, membership, signer);
    same("is known", found.is_some(), brain.knows(signer))?;
    let Some((added, out)) = found else {
        return Ok(());
    };
    let belongs = brain.belongs(signer);
    same("belongs", membership.belongs(id), belongs)?;
    same("is out", membership.is_out(id), !belongs)?;
    same("has no reason to be out", out.is_empty(), belongs)?;

    // "If several changes bring somebody in: the oldest that counts, or else the oldest." The clock
    // stands still in some tests, and then the id decides.
    let age = |c: &usize| {
        (
            !brain.counting().contains(*c),
            real.time(*c),
            real.op_id(*c),
        )
    };
    let first = brain.that_bring_in(signer).iter().min_by_key(age);
    let first = first.filter(|_| signer != FIRST_DEVICE && signer != FIRST_KIT);
    let place = |event: &Event| event.change.as_ref().and_then(|id| real.place(id));
    same("was brought in by", place(added), first)?;
    let counts = first.is_none_or(|change| brain.counting().contains(change));
    same(
        "was brought in by something that counts",
        added.counts,
        counts,
    )
}

fn same_reasons(real: &Real, brain: &Brain, membership: &Membership, signer: Signer) -> Check {
    let history = &real.history;
    let Some((_, out)) = find(real, membership, signer) else {
        return Ok(());
    };
    let contested = membership.is_contested(real.id(signer));
    same("is contested", contested, brain.is_contested(signer))?;
    let cut = |out: &Out| out.by.change.as_ref().and_then(|id| real.place(id));
    let cuts: Option<Vec<usize>> = out.iter().map(cut).collect();
    let cuts = cuts.ok_or("a reason is no change")?;
    let reasons: Set = cuts.iter().copied().collect();
    let expected = brain.reasons(signer);
    assert!(expected.len() < MAX_REASONS);
    same("reasons to be out", reasons, expected)?;
    let mut ways = Set::one(signer);
    for change in brain.that_bring_in(signer).iter() {
        let all = history.ground_of(change).with(change).iter();
        ways = ways.or(all.map(|change| history.change(change).by).collect());
    }
    for (out, cut) in out.iter().zip(&cuts) {
        let by = history.change(*cut).by;
        let counts = brain.counting().contains(*cut);
        same("a reason counts", out.by.counts, counts)?;
        same("whose reason it is", &out.by.by, real.id(by))?;
        same("whether that one is out", out.by_is_out, !brain.belongs(by))?;
        // "Who was shut out: itself, or somebody through whom it was brought in."
        let who = real.signer(&out.who).ok_or("nobody was shut out")?;
        let is_right = history.names_signer(*cut, who) && ways.contains(who);
        same("whether the cut names that one", is_right, true)?;
        let is_itself = history.names_signer(*cut, signer);
        same("is shut out itself", who == signer, is_itself)?;
    }
    // "First those that count, then the oldest."
    let age = |cut: &usize| (!brain.counting().contains(*cut), real.time(*cut));
    same("the reasons are in order", cuts.is_sorted_by_key(age), true)
}

fn same_keys(real: &Real, brain: &Brain, membership: &Membership) -> Check {
    let history = &real.history;
    let (first, others) = membership.epochs.split_first().ok_or("no vault key")?;
    let is_first = first.key == start().genesis.key && first.proof.is_none();
    same("the first key comes first", is_first, true)?;
    let is_announcement = |c: &usize| matches!(real.op(*c).action, Action::Epoch { .. });
    let expected: Set = brain.counting().iter().filter(is_announcement).collect();
    let mut announcements = Vec::new();
    for epoch in others {
        let is_it = |change: &usize| {
            let op = real.op(*change);
            let (key, proof) = match &op.action {
                Action::Epoch { key, proof } => (key, proof),
                _ => return false,
            };
            (op.at, &op.dev, key, Some(proof))
                == (epoch.at, &epoch.by, &epoch.key, epoch.proof.as_ref())
        };
        let found = expected.iter().find(is_it);
        announcements.push(found.ok_or("a key that nobody announced")?);
    }
    same("how many keys", announcements.len(), expected.len())?;
    // "The newest last. A key is newer than all others that its maker knew."
    let newest_last = announcements.iter().enumerate().all(|(place, change)| {
        let mut later = announcements[place..].iter();
        !later.any(|later| history.has_seen(*change, *later))
    });
    same("the newest key is the last one", newest_last, true)?;

    // `Ring::known` says that only a key with the right proof is a key of the brain.
    let clean = membership.epochs.iter().filter(|epoch| epoch.is_clean);
    let mut clean_keys = Set::EMPTY;
    for epoch in clean {
        let key = key_with(&epoch.key).ok_or("an unknown key")?;
        let right = vault_key(key).proof(&epoch.by);
        if epoch.proof.is_none() && key == FIRST_KEY || epoch.proof == Some(right) {
            clean_keys = clean_keys.with(key);
        }
    }
    // The real code also looks at announcements with a wrong proof. So it can take a key for doubtful
    // that is clean by rule 9, but not the other way round.
    let expected = brain.clean_keys();
    let too_many = clean_keys.without(expected);
    same("keys that are not clean", too_many, Set::EMPTY)?;
    let has_wrong_proof = |change| match history.change(change).act {
        Act::NewKey { key, proof: false } => Some(key),
        _ => None,
    };
    let unsure = brain.counting().iter().filter_map(has_wrong_proof);
    let missing = expected.without(clean_keys).without(unsure.collect());
    same("clean keys that are missing", missing, Set::EMPTY)
}

/// "The cuts that shut somebody out: they name them, or hit a change through which they were
/// brought in. That is one that brings them in, one that brings in its author, and so on."
fn cuts_against(brain: &Brain, real: &Real, signer: Signer) -> Set {
    let history = &real.history;
    let mut ways = Set::EMPTY;
    if signer != FIRST_DEVICE && signer != FIRST_KIT {
        for change in brain.that_bring_in(signer).iter() {
            ways = ways.or(history.ground_of(change)).with(change);
        }
    }
    let cuts = brain.here().iter().filter(|c| history.is_cut(*c));
    cuts.filter(|cut| {
        history.names_signer(*cut, signer) || ways.iter().any(|way| history.hits(*cut, way))
    })
    .collect()
}

/// A slow copy of `Store::last_to_count`: "those up to a time [...], or all that have arrived. In
/// both cases, they end before the first one that shuts out somebody in `keep`." And: "Whatever
/// comes after a later one is left out, even if it says that it is older."
pub fn last_to_count(
    real: &Real,
    arrived: Set,
    signer: Signer,
    until: Option<i64>,
    keep: &[Signer],
) -> Set {
    let brain = Brain::of(&real.history, arrived);
    let log = real.history.log(signer).and(brain.here());
    let against = keep.iter().map(|one| cuts_against(&brain, real, *one));
    let against = against.fold(Set::EMPTY, Set::or);
    let is_late = |change: &usize| until.is_some_and(|time| real.time(*change) > time);
    let late: Set = log.iter().filter(is_late).collect();
    real.history.last_before(log, log.and(against.or(late)))
}

/// A slow copy of `Store::read_as`: "as if nobody had shut out this device or recovery kit, or
/// somebody through whom it was brought in, and as if the logs in `ends` stopped at the given
/// changes."
pub fn read_as<'a>(
    real: &'a Real,
    arrived: Set,
    signer: Signer,
    ends: &BTreeMap<Signer, Set>,
) -> Brain<'a> {
    let history = &real.history;
    let brain = Brain::of(history, arrived);
    let mut gone = cuts_against(&brain, real, signer);
    for (signer, last) in ends {
        let log = history.log(*signer).and(brain.here());
        gone = gone.or(log.without(history.with_all_before(*last)));
    }
    // Whoever was only brought in by something that does not exist can't have signed anything.
    for change in brain.here().iter() {
        let author = history.change(change).by;
        let past = history.past(change).without(gone);
        let is_brought_in = past.iter().any(|other| history.brings_in(other, author));
        if author != FIRST_DEVICE && author != FIRST_KIT && !is_brought_in {
            gone = gone.with(change);
        }
    }
    Brain::without(history, arrived, gone)
}

/// Compare what a store has taken in, and what follows from it.
pub fn same_store(real: &Real, arrived: Set, store: &Store) -> Check {
    let brain = Brain::of(&real.history, arrived);
    let taken_in = real.places(store.entries().map(|entry| &entry.id));
    same("what is taken in", taken_in, brain.here())?;
    let counted = real.places(store.counted().map(|entry| &entry.id));
    same("what the store counts", counted, brain.counting())?;
    for signer in real.history.signers() {
        let log = real.history.log(signer).and(brain.here());
        let expected = real.heads(real.history.log_ends(log));
        let heads = store.heads().remove(real.id(signer)).unwrap_or_default();
        same("the ends of a log", heads, expected)?;
    }
    same_members(real, &brain, &store.state().membership)
}
