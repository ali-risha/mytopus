//! A new brain that goes on where an old one ended.
//!
//! The person needs one if the old brain can't be made safe again: because somebody with a stolen
//! computer has shut out all the others, or because somebody had the recovery kit together with the
//! encrypted copy. The new brain has other keys, and nobody else belongs to it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;

use crate::blobs::Blob;
use crate::body::Author;
use crate::chats::Chats;
use crate::ids::{DeviceId, Digest, ItemId, OpId};
use crate::op::Action;
use crate::setup::{Opened, SetupError};
use crate::state::{Contents, Item, State};
use crate::store::{Store, StoreError};

/// So many versions, and about so many bytes of contents, are written at a time.
const MANY: usize = 500;
const MANY_BYTES: usize = 32 << 20;

/// One version of an entry, by its place in the list of versions.
struct Step<'a> {
    at: i64,
    item: &'a Item,
    index: usize,
}

/// All versions in the order in which they were made, but none before those that it is built on.
fn steps(state: &State, now: i64) -> Vec<Step<'_>> {
    let mut steps = Vec::new();
    for item in state.items.values().filter(|item| !item.forgotten) {
        let mut times: Vec<i64> = Vec::with_capacity(item.versions.len());
        for (index, version) in item.versions.iter().enumerate() {
            let before = version.parents.iter().map(|i| times[*i]).max();
            // A clock can have been wrong. The new brain does not begin with a time to come.
            let at = version.at.min(now).max(before.unwrap_or(i64::MIN));
            steps.push(Step { at, item, index });
            times.push(at);
        }
    }
    steps.sort_by(|a, b| (a.at, &a.item.id, a.index).cmp(&(b.at, &b.item.id, b.index)));
    steps
}

/// The text of a version and the files that belong to it, as far as they are here.
fn contents(old: &Store, digest: &Digest) -> io::Result<Vec<Blob>> {
    let body = old.body(digest);
    let files = body.iter().flat_map(|body| body.files.values());
    let all = std::iter::once(digest).chain(files.map(|file| &file.blob));
    let blobs = all.map(|digest| old.blobs().get(digest));
    blobs.filter_map(Result::transpose).collect()
}

/// Write into a new brain what an old one knows: all entries with their older versions, what waits
/// for the person, and the chats. Entries keep their ids. So the files, the settings and the logins
/// of this computer still belong to them. All of it now comes from this computer, whichever it came
/// from before.
///
/// What was erased for good stays erased. What had not arrived in the old brain is missing in the
/// new one as well, and the new one knows that, too. What somebody writes into the old brain in the
/// meantime is not in the new one, so [hold](Store::hold) it.
///
/// Chats that a computer in `not_theirs` has saved last stay behind. Unlike a change, a chat does not
/// say when it was signed, so nobody knows which of them are from before the theft.
pub fn take_over(
    old: &Opened,
    new: &mut Opened,
    not_theirs: &BTreeSet<DeviceId>,
) -> Result<(), SetupError> {
    let state = old.store.state();
    if state.newer {
        return Err(StoreError::Newer.into());
    }
    let mut steps = steps(state, new.store.now()).into_iter().peekable();
    let mut names: HashMap<(&ItemId, usize), OpId> = HashMap::new();
    let mut copied: HashSet<Digest> = HashSet::new();
    while steps.peek().is_some() {
        new.store.write(|w| {
            let mut size = 0;
            for Step { at, item, index } in steps.by_ref().take(MANY) {
                let version = &item.versions[index];
                let parents = version.parents.iter();
                let parents = parents.map(|i| names[&(&item.id, *i)].clone()).collect();
                let is_open = version.waiting || version.rejected;
                let action = match &version.body {
                    Some(body) => {
                        for blob in contents(&old.store, body)? {
                            if copied.insert(blob.digest()) {
                                size += blob.data.len();
                                w.add_as_it_is(blob);
                            }
                        }
                        Action::Put {
                            item: item.id.clone(),
                            kind: item.kind,
                            parents,
                            body: body.clone(),
                            ok: !is_open,
                            hold: is_open,
                        }
                    }
                    None => Action::Delete {
                        item: item.id.clone(),
                        kind: item.kind,
                        parents,
                        by: version.deleted_by.clone().unwrap_or_else(Author::person),
                    },
                };
                let name = w.add_at(at, action)?;
                if version.rejected {
                    let (item, op) = (item.id.clone(), name.clone());
                    w.add_at(at, Action::Reject { item, op })?;
                }
                names.insert((&item.id, index), name);
                if size > MANY_BYTES {
                    break;
                }
            }
            Ok::<_, SetupError>(())
        })?;
    }

    let old_chats = Chats::new(&old.store, &old.ring);
    let erased_chats = Chats::new(&new.store, &new.ring).erased_in(&old_chats)?;
    new.store.write(|w| {
        // Files of an erased entry can still be on another computer, and an agent can still have an
        // erased chat. The brain has to know that nobody wants them.
        for item in state.items.values().filter(|item| item.forgotten) {
            let at = item.versions.last().map_or(0, |version| version.at);
            let deletion = Action::Delete {
                item: item.id.clone(),
                kind: item.kind,
                parents: Vec::new(),
                by: Author::person(),
            };
            w.add_at(at, deletion)?;
            let (item, blobs) = (item.id.clone(), BTreeSet::new());
            w.add_at(at, Action::Forget { item, blobs })?;
        }
        for chat in erased_chats {
            w.add(Action::ForgetChat { chat })?;
        }
        Ok::<_, StoreError>(())
    })?;
    Ok(Chats::new(&new.store, &new.ring).take_over(&old_chats, not_theirs)?)
}
