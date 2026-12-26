//! Works out which changes from the storage can be used.
//!
//! Whoever had a key of the brain at some time can write a pack with anything in it. So every change
//! is checked by rule 3 of the part "Who belongs to the brain" in `docs/design.md`. Nothing but the
//! change and what its author had seen decides about it, so all computers take in the same ones.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::graph::{Graph, Waiting};
use crate::ids::{DeviceId, Digest, OpId, VaultId};
use crate::keys::PublicKey;
use crate::membership::Membership;
use crate::op::{Action, Op, OpError, Signed, check_recovery_proof, text_to_sign};
use crate::state::Entry;
use crate::store::{Ingested, bodies_of};

/// These changes are more than rule 10 allows.
#[derive(Debug)]
pub(crate) struct TooMuch;

/// A change that is not taken in yet.
struct Candidate {
    entry: Entry,
    text: String,
    /// The id of a change says nothing about its signature. So anybody can send a copy with a wrong
    /// one, and that must not stop the right one.
    signatures: BTreeSet<String>,
}

impl Candidate {
    /// Throw away wrong signatures. Returns how many there were.
    fn check(&mut self, vault: &VaultId, key: &PublicKey) -> usize {
        let text = text_to_sign(vault, &self.text);
        let before = self.signatures.len();
        self.signatures
            .retain(|signature| key.verify(&text, signature));
        before - self.signatures.len()
    }
}

/// What became of changes from the storage.
pub(crate) struct Taken<'a> {
    /// Everything that was taken in, now and before.
    pub graph: Cow<'a, Graph>,
    /// The new changes, each one after everything that it names.
    pub accepted: Vec<(Signed, Entry)>,
    /// Changes that name others which have not arrived.
    waiting: Vec<Candidate>,
    /// Changes that only a newer Mytopus understands, with their authors.
    newer: BTreeMap<OpId, (DeviceId, Vec<Signed>)>,
    refused: usize,
}

/// Take in changes. `known` has the signed text of those that were taken in before.
pub(crate) fn take_in<'a>(
    vault: &VaultId,
    graph: &'a Graph,
    known: &BTreeMap<DeviceId, Vec<Signed>>,
    changes: Vec<Signed>,
) -> Result<Taken<'a>, TooMuch> {
    let mut taken = Taken {
        graph: Cow::Borrowed(graph),
        accepted: Vec::new(),
        waiting: Vec::new(),
        newer: BTreeMap::new(),
        refused: 0,
    };
    let mut candidates: BTreeMap<OpId, Candidate> = BTreeMap::new();
    for signed in changes {
        let id = signed.id();
        if let Some((signer, index)) = graph.find(&id) {
            let same = known.get(signer).and_then(|log| log.get(index));
            if same != Some(&signed) && !is_signed_by(vault, graph, signer, &signed) {
                taken.refused += 1;
            }
            continue;
        }
        if let Some(candidate) = candidates.get_mut(&id) {
            candidate.signatures.insert(signed.sig);
            continue;
        }
        match (signed.read(), signed.author()) {
            (Ok(op), _) => {
                let candidate = Candidate {
                    entry: Entry { id: id.clone(), op },
                    text: signed.op,
                    signatures: BTreeSet::from([signed.sig]),
                };
                candidates.insert(id, candidate);
            }
            (Err(OpError::Newer), Some(author)) => {
                let (_, copies) = taken.newer.entry(id).or_insert((author, Vec::new()));
                copies.push(signed);
            }
            (Err(_), _) => taken.refused += 1,
        }
    }
    let mut open = Waiting::new(
        candidates.into_values(),
        |candidate| &candidate.entry.op,
        |id| graph.has(id),
    );
    while let Some(mut candidate) = open.next() {
        let key = match author_key(vault, &taken.graph, &candidate.entry.op) {
            Some(key) => key.clone(),
            // This text can never be right, no matter who signs it. The same goes for all changes
            // that name it.
            None => {
                let mut void = vec![candidate];
                while let Some(candidate) = void.pop() {
                    taken.refused += candidate.signatures.len();
                    void.extend(open.is_void(&candidate.entry.id));
                }
                continue;
            }
        };
        taken.refused += candidate.check(vault, &key);
        // Without a right signature, it can still come with one.
        if let Some(sig) = candidate.signatures.pop_first() {
            let (op, entry) = (candidate.text, candidate.entry);
            let signed = Signed { op, sig };
            taken.graph.to_mut().add(&signed, &entry);
            if taken.graph.is_too_large() {
                return Err(TooMuch);
            }
            open.is_here_now(&entry.id);
            taken.accepted.push((signed, entry));
        }
    }
    if taken.graph.is_too_much() {
        return Err(TooMuch);
    }
    for mut candidate in open.rest() {
        if let Some(author) = taken.graph.signers.get(&candidate.entry.op.dev) {
            taken.refused += candidate.check(vault, &author.key);
        }
        if !candidate.signatures.is_empty() {
            taken.waiting.push(candidate);
        }
    }
    for (author, copies) in taken.newer.values_mut() {
        let before = copies.len();
        if taken.graph.signers.contains_key(author) {
            copies.retain(|signed| is_signed_by(vault, &taken.graph, author, signed));
        }
        taken.refused += before - copies.len();
    }
    taken.newer.retain(|_, (_, copies)| !copies.is_empty());
    Ok(taken)
}

fn is_signed_by(vault: &VaultId, graph: &Graph, signer: &DeviceId, signed: &Signed) -> bool {
    let signer = graph.signers.get(signer);
    signer.is_some_and(|signer| signed.verify(vault, &signer.key))
}

/// The key that has to have signed a change. Everything that it names is here. `None` if it can't be
/// right, whoever has signed it.
fn author_key<'a>(vault: &VaultId, graph: &'a Graph, op: &Op) -> Option<&'a PublicKey> {
    let mut names = op.names();
    let is_right_name =
        |(signer, id): (&DeviceId, &OpId)| graph.find(id).is_some_and(|(by, _)| by == signer);
    if !names.all(is_right_name) || op.seq != graph.next_seq(&op.prev) {
        return None;
    }
    let author = graph.signers.get(&op.dev)?;
    let is_brought_in = author.is_first || {
        let past = graph.past_of(op.names().map(|(_, id)| id));
        author.added.iter().any(|change| past.has(*change))
    };
    let is_allowed = !author.is_kit || op.action.is_for_kits();
    let is_fine = match &op.action {
        Action::DeviceAdd { key, .. } => key.is_valid(),
        Action::RecoverySet { key, proof, .. } => {
            key.is_valid() && check_recovery_proof(vault, key, proof)
        }
        _ => true,
    };
    (is_brought_in && is_allowed && is_fine).then_some(&author.key)
}

impl Taken<'_> {
    /// The contents that belong to changes which wait.
    pub fn wanted_later(&self) -> Vec<Digest> {
        bodies_of(self.waiting.iter().map(|candidate| &candidate.entry)).collect()
    }

    /// What to say about these changes if that is what they make of the members. The contents that
    /// are left are still missing in it.
    pub fn report(&self, membership: &Membership) -> Ingested {
        let mut report = Ingested {
            added: self.accepted.len(),
            refused: self.refused,
            ..Ingested::default()
        };
        let waiting = self.waiting.iter().map(|candidate| &candidate.entry.id);
        let arrived: HashSet<&OpId> = waiting.chain(self.newer.keys()).collect();
        for Candidate {
            entry,
            text,
            signatures,
        } in &self.waiting
        {
            let copies = signatures.iter().map(|sig| Signed {
                op: text.clone(),
                sig: sig.clone(),
            });
            report.left.ops.extend(copies);
            // Somebody who is out could name anything.
            if !membership.is_out(&entry.op.dev) {
                let names = entry.op.names();
                let missing = names.filter(|(_, id)| !self.graph.has(id) && !arrived.contains(id));
                report
                    .missing
                    .extend(missing.map(|(signer, _)| signer.clone()));
            }
        }
        for (author, copies) in self.newer.values() {
            report.newer |= membership.belongs(author);
            report.left.ops.extend(copies.iter().cloned());
        }
        report
    }
}
