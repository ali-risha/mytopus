//! What is in the packs of the storage, and who can read that.
//!
//! Every computer tidies up the storage, and nothing may get lost by that. So this remembers what each
//! computer and each recovery kit could have had at some moment.

use std::collections::{BTreeMap, BTreeSet};

use mytopus_core::op::Action;
use mytopus_core::pack::Pack;
use mytopus_core::state::Entry;
use mytopus_core::store::Store;

/// A change or a content, by its id or its hash.
pub type Item = String;

/// Somebody who opens packs: a computer of the person, or a recovery kit on paper.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reader {
    Computer(usize),
    Kit(usize),
}

pub struct Content {
    /// The vault key that opens it.
    pub key: usize,
    pub items: BTreeSet<Item>,
}

#[derive(Default)]
pub struct Library {
    /// What was ever written. A pack never changes.
    packs: BTreeMap<String, Content>,
    /// What was on their disk, or in a pack that they could open.
    could_have: BTreeMap<Reader, BTreeSet<Item>>,
}

/// All changes and contents that a computer has itself.
pub fn on_disk(store: &Store) -> BTreeSet<Item> {
    let mut items = BTreeSet::new();
    for Entry { id, op } in store.entries() {
        items.insert(id.to_string());
        if let Action::Put { body, .. } = &op.action
            && store.blobs().has(body)
        {
            items.insert(body.to_string());
        }
    }
    items
}

impl Library {
    pub fn add(&mut self, name: &str, key: usize, pack: &Pack) {
        let changes = pack.ops.iter().map(|signed| signed.id().to_string());
        let contents = pack.blobs.keys().map(|digest| digest.to_string());
        let content = Content {
            key,
            items: changes.chain(contents).collect(),
        };
        self.packs.insert(name.to_owned(), content);
    }

    /// Nothing if none of the computers has the key.
    pub fn content(&self, name: &str) -> Option<&Content> {
        self.packs.get(name)
    }

    /// What is in those of these packs that the keys open.
    pub fn read(&self, names: &[String], keys: &BTreeSet<usize>) -> BTreeSet<Item> {
        let packs = names.iter().filter_map(|name| self.content(name));
        let open = packs.filter(|content| keys.contains(&content.key));
        open.flat_map(|content| content.items.iter().cloned())
            .collect()
    }

    /// Remember what somebody can have now. Returns what they could have had before, but can't any
    /// more.
    pub fn look(&mut self, reader: Reader, now: BTreeSet<Item>) -> BTreeSet<Item> {
        let before = self.could_have.entry(reader).or_default();
        let lost = before.difference(&now).cloned().collect();
        before.extend(now);
        lost
    }
}
