//! Rules 1 to 9 of "Who belongs to the brain" in `docs/design.md`, word by word.
//!
//! This was written from the text of the rules alone, without a look at the real code. So the two
//! can be compared, and a mistake only stays hidden if two people made it. If the text changes, this
//! follows the text and not the code. There is one function for each rule, in the order of the text.
//! Nothing here tries to be fast or clever.

use std::fmt;

use super::set::Set;

/// A device or a recovery kit. The first two are from the genesis record.
pub type Signer = usize;
pub const FIRST_DEVICE: Signer = 0;
pub const FIRST_KIT: Signer = 1;

/// A vault key. The genesis record names the first one.
pub type Key = usize;
pub const FIRST_KEY: Key = 0;

/// What a change does. Changes are named by their place in the [`History`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Contents, approvals and all else that has nothing to do with members.
    Save,
    /// `device-add`
    Add(Signer),
    /// `device-remove`
    Remove { who: Signer, last: Set },
    /// `recovery-set`
    NewKit {
        kit: Signer,
        old: Vec<(Signer, Set)>,
    },
    /// `epoch`. Without the right proof, it does not make the key one of the brain.
    NewKey { key: Key, proof: bool },
    /// An action that only a newer Mytopus knows.
    Unknown,
}

/// One signed change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub by: Signer,
    pub number: u64,
    pub prev: Set,
    /// The real changes name others together with the id of their author. Here, the number of a
    /// change is enough.
    pub seen: Set,
    pub act: Act,
    /// The date that the author claims. Only rule 9 looks at it.
    pub at: i64,
    /// Something that can be told from the change alone is wrong: the text, the size, the
    /// signature, the proof of a new kit, a key that can't be one, or a wrong id next to a hash.
    pub broken: bool,
}

/// Every change that anybody ever signed. Each one comes after all that it names.
#[derive(Debug, Clone, Default)]
pub struct History {
    signers: Vec<(String, bool)>,
    changes: Vec<Change>,
    /// Empty as long as nobody has really written the change.
    hashes: Vec<String>,
    /// Rule 2, remembered for every change.
    pasts: Vec<Set>,
    /// Rule 3: what nobody ever takes in.
    refused: Set,
}

impl History {
    /// A brain with nothing but the genesis record.
    pub fn new(first_device: &str, first_kit: &str) -> Self {
        let mut history = Self::default();
        history.device(first_device);
        history.kit(first_kit);
        history
    }

    pub fn device(&mut self, name: &str) -> Signer {
        self.signers.push((name.to_owned(), false));
        self.signers.len() - 1
    }

    pub fn kit(&mut self, name: &str) -> Signer {
        self.signers.push((name.to_owned(), true));
        self.signers.len() - 1
    }

    /// Add a signed change. Its place in the history is its name from now on.
    pub fn push(&mut self, change: Change) -> usize {
        let place = self.changes.len();
        let past = self.past_of(&change);
        assert!(past.is_part_of(Set::below(place)));
        if self.has_to_be_refused(&change, past) {
            self.refused = self.refused.with(place);
        }
        self.changes.push(change);
        self.hashes.push(String::new());
        self.pasts.push(past);
        place
    }

    /// Somebody has written this change, so its real time and hash are known now.
    pub fn is_written(&mut self, place: usize, at: i64, hash: &str) {
        self.changes[place].at = at;
        self.hashes[place] = hash.to_owned();
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn all(&self) -> Set {
        Set::below(self.len())
    }

    pub fn change(&self, place: usize) -> &Change {
        &self.changes[place]
    }

    pub fn signers(&self) -> std::ops::Range<Signer> {
        0..self.signers.len()
    }

    pub fn signer_name(&self, signer: Signer) -> &str {
        &self.signers[signer].0
    }

    // Rule 1. Signers.

    /// A kit has another id than a device, even if somebody uses one key for both. So it is always
    /// clear which of the two a signer is.
    pub fn is_kit(&self, signer: Signer) -> bool {
        self.signers[signer].1
    }

    fn is_from_genesis(signer: Signer) -> bool {
        signer == FIRST_DEVICE || signer == FIRST_KIT
    }

    /// Whether the change brings this signer in.
    pub fn brings_in(&self, change: usize, signer: Signer) -> bool {
        match self.changes[change].act {
            Act::Add(who) => who == signer && !self.is_kit(who),
            Act::NewKit { kit, .. } => kit == signer && self.is_kit(kit),
            _ => false,
        }
    }

    /// Everything that somebody signed.
    pub fn log(&self, signer: Signer) -> Set {
        (0..self.len())
            .filter(|change| self.changes[*change].by == signer)
            .collect()
    }

    // Rule 2. What a change has seen.

    /// Everything that a change names itself.
    fn names(change: &Change) -> Set {
        let in_action = match &change.act {
            Act::Remove { last, .. } => *last,
            Act::NewKit { old, .. } => old.iter().fold(Set::EMPTY, |all, (_, last)| all.or(*last)),
            _ => Set::EMPTY,
        };
        change.prev.or(change.seen).or(in_action)
    }

    fn past_of(&self, change: &Change) -> Set {
        let named = Self::names(change);
        named
            .iter()
            .fold(named, |past, other| past.or(self.pasts[other]))
    }

    pub fn past(&self, change: usize) -> Set {
        self.pasts[change]
    }

    pub fn has_seen(&self, change: usize, other: usize) -> bool {
        self.pasts[change].contains(other)
    }

    // Rule 3. What is taken in.

    /// Whether a change is thrown away for good, or waits for one that was thrown away.
    fn has_to_be_refused(&self, change: &Change, past: Set) -> bool {
        let is_by = |set: Set, signer| set.is_part_of(self.log(signer));
        let named_by_others = match &change.act {
            Act::Remove { who, last } => !is_by(*last, *who),
            Act::NewKit { old, .. } => old.iter().any(|(who, last)| !is_by(*last, *who)),
            _ => false,
        };
        let nobody_brings_the_author_in = !Self::is_from_genesis(change.by)
            && !past.iter().any(|other| self.brings_in(other, change.by));
        let highest = change.prev.iter().map(|other| self.changes[other].number);
        change.broken
            || nobody_brings_the_author_in
            || !is_by(change.prev, change.by)
            || !change.seen.and(self.log(change.by)).is_empty()
            || named_by_others
            || change.number != highest.max().unwrap_or(0) + 1
            || !past.and(self.refused).is_empty()
    }

    pub fn is_refused(&self, change: usize) -> bool {
        self.refused.contains(change)
    }

    /// What a device takes in if these changes arrive: those with all of their past.
    pub fn taken_in(&self, arrived: Set) -> Set {
        arrived
            .without(self.refused)
            .iter()
            .filter(|change| self.pasts[*change].is_part_of(arrived))
            .collect()
    }

    // Rule 4. Cuts.

    pub fn is_cut(&self, change: usize) -> bool {
        matches!(
            self.changes[change].act,
            Act::Remove { .. } | Act::NewKit { .. }
        )
    }

    /// Whom a cut names, each with the last ones of their changes that count.
    fn named(&self, cut: usize) -> Vec<(Signer, Set)> {
        match &self.changes[cut].act {
            Act::Remove { who, last } if !self.is_kit(*who) => vec![(*who, *last)],
            Act::NewKit { old, .. } => {
                let kits = old.iter().filter(|(who, _)| self.is_kit(*who));
                kits.copied().collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn names_signer(&self, cut: usize, signer: Signer) -> bool {
        self.last_for(cut, signer).is_some()
    }

    /// Which changes of this signer are the last ones that count for this cut.
    pub fn last_for(&self, cut: usize, signer: Signer) -> Option<Set> {
        let named = self.named(cut).into_iter();
        named
            .filter(|(who, _)| *who == signer)
            .map(|(_, last)| last)
            .next()
    }

    /// These changes, and those before them in the same log.
    pub fn with_all_before(&self, last: Set) -> Set {
        // A change comes after all that it names, so one walk from the newest to the oldest will do.
        let newest_first = (0..self.len()).rev();
        newest_first.fold(last, |all, change| match all.contains(change) {
            true => all.or(self.changes[change].prev),
            false => all,
        })
    }

    pub fn hits(&self, cut: usize, change: usize) -> bool {
        cut != change
            && self.named(cut).iter().any(|(who, last)| {
                self.changes[change].by == *who && !self.with_all_before(*last).contains(change)
            })
    }

    /// The changes through which the author of a change was brought in, those through which their
    /// authors were brought in, and so on. Somebody signs only after they were brought in, so this
    /// looks only at what each change has seen. All of them have to be among those that are `here`.
    pub fn ground_of(&self, change: usize, here: Set) -> Set {
        let mut ground = Set::EMPTY;
        let mut open = vec![change];
        while let Some(change) = open.pop() {
            let author = self.changes[change].by;
            for other in self.pasts[change].and(here).without(ground).iter() {
                if !Self::is_from_genesis(author) && self.brings_in(other, author) {
                    ground = ground.with(other);
                    open.push(other);
                }
            }
        }
        ground
    }

    // Rule 5. What stands.

    /// Whether a change stands if there are only these changes `here`, and these cuts are applied.
    pub fn stands(&self, change: usize, here: Set, applied: Set) -> bool {
        let author = self.changes[change].by;
        let mut past = self.pasts[change].and(here).iter();
        !applied.iter().any(|cut| self.hits(cut, change))
            && (Self::is_from_genesis(author)
                || past.any(|other| {
                    self.brings_in(other, author) && self.stands(other, here, applied)
                }))
    }

    /// A short name that never changes, for example `A3` for the third change that A signed.
    pub fn name(&self, change: usize) -> String {
        let by = self.changes[change].by;
        let count = self.log(by).and(Set::below(change + 1)).len();
        format!("{}{count}", self.signer_name(by))
    }
}

/// What follows from the changes that one device has taken in.
#[derive(Debug, Clone, Copy)]
pub struct Brain<'a> {
    history: &'a History,
    here: Set,
    /// Rule 9 works everything out once more, while these "hit and name nobody in rules 7 and 8".
    ignored: Set,
    counting: Set,
    taken_back: Set,
}

impl<'a> Brain<'a> {
    pub fn of(history: &'a History, arrived: Set) -> Self {
        Self::without(history, arrived, Set::EMPTY)
    }

    /// The same as if some of the changes that were taken in did not exist.
    pub fn without(history: &'a History, arrived: Set, gone: Set) -> Self {
        Self::work_out(history, history.taken_in(arrived).without(gone), Set::EMPTY)
    }

    /// Rules 6 and 7 need each other. "So start with nothing that counts, and use them in turn
    /// until nothing new comes in."
    fn work_out(history: &'a History, here: Set, ignored: Set) -> Self {
        let mut brain = Self {
            history,
            here,
            ignored,
            counting: Set::EMPTY,
            taken_back: Set::EMPTY,
        };
        loop {
            let cuts = brain.cuts().iter();
            brain.taken_back = cuts.filter(|cut| brain.is_taken_back(*cut)).collect();
            let changes = here.iter();
            let counting = changes.filter(|c| brain.has_to_count(*c)).collect();
            if counting == brain.counting {
                return brain;
            }
            brain.counting = counting;
        }
    }

    /// The same, but it looks at one change after the other in this order, as often as it takes.
    /// "There is one result, whatever is looked at first."
    pub fn one_by_one(history: &'a History, arrived: Set, order: &[usize]) -> Self {
        let mut brain = Self {
            history,
            here: history.taken_in(arrived),
            ignored: Set::EMPTY,
            counting: Set::EMPTY,
            taken_back: Set::EMPTY,
        };
        loop {
            let before = (brain.counting, brain.taken_back);
            for change in order.iter().filter(|c| brain.here.contains(**c)) {
                if history.is_cut(*change) && brain.is_taken_back(*change) {
                    brain.taken_back = brain.taken_back.with(*change);
                }
                if brain.has_to_count(*change) {
                    brain.counting = brain.counting.with(*change);
                }
            }
            if (brain.counting, brain.taken_back) == before {
                return brain;
            }
        }
    }

    fn cuts(&self) -> Set {
        let changes = self.here.iter();
        changes.filter(|c| self.history.is_cut(*c)).collect()
    }

    // Rule 6. What is taken back.

    fn is_taken_back(&self, cut: usize) -> bool {
        let history = self.history;
        let applied = self.cuts().and(self.counting).iter().filter(|other| {
            history.has_seen(*other, cut) || history.is_kit(history.change(*other).by)
        });
        !history.stands(cut, self.here, applied.collect())
    }

    /// The cuts that hold, "even if they do not count themselves".
    pub fn holding(&self) -> Set {
        self.cuts().without(self.taken_back)
    }

    // Rule 7. What counts.

    /// "If it is signed with a kit, it also has to be a `device-add`, a `device-remove` or a
    /// `recovery-set`. Nothing else that a kit signs ever counts."
    fn has_to_count(&self, change: usize) -> bool {
        let history = self.history;
        let author = history.change(change).by;
        let is_for_kits = matches!(
            history.change(change).act,
            Act::Add(_) | Act::Remove { .. } | Act::NewKit { .. }
        );
        let author_is_in = History::is_from_genesis(author)
            || history
                .past(change)
                .and(self.counting)
                .iter()
                .any(|other| history.brings_in(other, author));
        (is_for_kits || !history.is_kit(author))
            && author_is_in
            && !self
                .holding()
                .without(self.ignored)
                .iter()
                .any(|cut| history.hits(cut, change))
    }

    pub fn counting(&self) -> Set {
        self.counting
    }

    /// The changes that were taken in.
    pub fn here(&self) -> Set {
        self.here
    }

    // Rule 8. Who belongs.

    /// The changes that bring somebody in, whether they count or not.
    pub fn that_bring_in(&self, signer: Signer) -> Set {
        let changes = self.here.iter();
        changes
            .filter(|c| self.history.brings_in(*c, signer))
            .collect()
    }

    /// Whether anybody ever said that this signer is a part of the brain.
    pub fn knows(&self, signer: Signer) -> bool {
        History::is_from_genesis(signer) || !self.that_bring_in(signer).is_empty()
    }

    fn is_brought_in(&self, signer: Signer) -> bool {
        History::is_from_genesis(signer)
            || !self.that_bring_in(signer).and(self.counting).is_empty()
    }

    fn holding_cuts_that_name(&self, signer: Signer) -> Set {
        let cuts = self.holding().without(self.ignored).iter();
        cuts.filter(|cut| self.history.names_signer(*cut, signer))
            .collect()
    }

    pub fn belongs(&self, signer: Signer) -> bool {
        self.is_brought_in(signer) && self.holding_cuts_that_name(signer).is_empty()
    }

    /// Everybody who belongs.
    pub fn members(&self) -> Set {
        let signers = self.history.signers();
        signers.filter(|signer| self.belongs(*signer)).collect()
    }

    /// Why somebody is out: "all cuts that hold and name it. If no change that brings it in counts,
    /// then the cuts that hold and hit one of these changes are reasons, too, and so are those that
    /// hit a change through which the authors of these changes were brought in."
    pub fn reasons(&self, signer: Signer) -> Set {
        let history = self.history;
        let named = self.holding_cuts_that_name(signer);
        if self.is_brought_in(signer) {
            return named;
        }
        let first = self.that_bring_in(signer);
        let ground = first
            .iter()
            .fold(first, |all, c| all.or(history.ground_of(c, self.here)));
        let cuts = self.holding().iter();
        let hit = cuts.filter(|cut| ground.iter().any(|change| history.hits(*cut, change)));
        named.or(hit.collect())
    }

    pub fn is_contested(&self, signer: Signer) -> bool {
        self.knows(signer)
            && !self.belongs(signer)
            && self.reasons(signer).and(self.counting).is_empty()
    }

    /// Everybody who is out, but contested.
    pub fn contested(&self) -> Set {
        let signers = self.history.signers();
        signers
            .filter(|signer| self.is_contested(*signer))
            .collect()
    }

    // Rule 9. Vault keys.

    fn announced(&self, change: usize) -> Option<Key> {
        match self.history.change(change).act {
            Act::NewKey { key, .. } => Some(key),
            _ => None,
        }
    }

    /// The changes that count and announce this key, "also those with a wrong proof".
    pub fn announcements(&self, key: Key) -> Set {
        let all = self.counting.iter();
        all.filter(|c| self.announced(*c) == Some(key)).collect()
    }

    /// All announcements that count, the oldest first. "Of two others, the one that has seen more
    /// announcements that count is newer, or else the one with the later time, or else the one with
    /// the higher hash."
    pub fn announcements_by_age(&self) -> Vec<usize> {
        let history = self.history;
        let all = self.counting.iter();
        let all: Set = all.filter(|c| self.announced(*c).is_some()).collect();
        let mut by_age: Vec<usize> = all.iter().collect();
        by_age.sort_by_key(|place| {
            let seen = history.past(*place).and(all).len();
            // Without a hash, the place has to do.
            (seen, history.change(*place).at, &history.hashes[*place])
        });
        by_age
    }

    /// "A vault key is one of the brain if the genesis record names it, or if an `epoch` that counts
    /// announces it with the right proof."
    pub fn is_key(&self, key: Key) -> bool {
        let right = Act::NewKey { key, proof: true };
        let mut announcements = self.announcements(key).iter();
        key == FIRST_KEY || announcements.any(|place| self.history.change(place).act == right)
    }

    /// Whether nobody who is out can have got this key from one of the others. "If several
    /// announcements of a key count, all of them have to pass."
    pub fn is_clean(&self, key: Key) -> bool {
        let announcements = self.announcements(key).iter();
        self.is_key(key)
            && (key != FIRST_KEY || self.genesis_passes())
            && announcements.into_iter().all(|place| self.passes(place))
    }

    /// "Only the five newest announcements that count can pass."
    fn passes(&self, announcement: usize) -> bool {
        let mut newest_first = self.announcements_by_age().into_iter().rev();
        newest_first
            .position(|place| place == announcement)
            .is_some_and(|newer| newer < 5)
            && self.nobody_else_can_have_it(self.history.past(announcement))
    }

    /// "The genesis record is the oldest one", and it "has seen none" of the cuts.
    fn genesis_passes(&self) -> bool {
        self.announcements_by_age().len() < 5 && self.nobody_else_can_have_it(Set::EMPTY)
    }

    fn nobody_else_can_have_it(&self, seen: Set) -> bool {
        let unseen = self.holding().without(seen);
        let once_more = Self::work_out(self.history, self.here, unseen);
        once_more.members().is_part_of(self.members())
    }

    /// The keys that new files may be encrypted with.
    pub fn clean_keys(&self) -> Set {
        let announced = self.counting.iter().filter_map(|c| self.announced(c));
        let keys = announced.chain([FIRST_KEY]).collect::<Set>();
        keys.iter().filter(|key| self.is_clean(*key)).collect()
    }
}

/// The whole history in plain words, for when a test fails.
impl fmt::Display for History {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = |changes: Set| match changes.is_empty() {
            true => "nothing".to_owned(),
            false => changes
                .iter()
                .map(|c| self.name(c))
                .collect::<Vec<_>>()
                .join(" "),
        };
        for place in 0..self.len() {
            let change = self.change(place);
            let what = match &change.act {
                Act::Save => "saves something".to_owned(),
                Act::Add(who) => format!("adds {}", self.signer_name(*who)),
                Act::Remove { who, last } => {
                    format!("removes {}, last: {}", self.signer_name(*who), names(*last))
                }
                Act::NewKit { kit, old } => {
                    let old = old
                        .iter()
                        .map(|(who, last)| {
                            format!("{}, last: {}", self.signer_name(*who), names(*last))
                        })
                        .collect::<Vec<_>>();
                    format!(
                        "makes the kit {} in place of [{}]",
                        self.signer_name(*kit),
                        old.join("; ")
                    )
                }
                Act::NewKey { key, proof } => match proof {
                    true => format!("announces the vault key {key}"),
                    false => format!("announces the vault key {key} with a wrong proof"),
                },
                Act::Unknown => "does something that only a newer version knows".to_owned(),
            };
            let refused = match self.is_refused(place) {
                true => " (thrown away)",
                false => "",
            };
            // Only the newest ones, because these say it all.
            let past = self.past(place).iter();
            let ends = past.filter(|c| !self.past(place).iter().any(|o| self.has_seen(o, *c)));
            writeln!(
                f,
                "{:>4}: {} {what}{refused}. It has seen: {}",
                self.name(place),
                self.signer_name(change.by),
                names(ends.collect())
            )?;
        }
        Ok(())
    }
}
