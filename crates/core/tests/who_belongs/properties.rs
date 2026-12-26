//! What has to be true for every history, and for everything that one computer can know of it.

use super::histories::World;
use super::reference::{Act, Brain, FIRST_DEVICE, FIRST_KEY, FIRST_KIT, History, Signer};
use super::set::Set;

/// `Ok(false)` if there was nothing to check.
pub type Check = Result<bool, String>;

fn wrong(text: impl Into<String>) -> Check {
    Err(text.into())
}

fn names(history: &History, signers: Set) -> String {
    let names = signers.iter().map(|s| history.signer_name(s));
    names.collect::<Vec<_>>().join(" ")
}

fn changes(history: &History, changes: Set) -> String {
    let names = changes.iter().map(|change| history.name(change));
    names.collect::<Vec<_>>().join(" ")
}

/// "There is one result, whatever is looked at first."
pub fn there_is_one_result(history: &History, view: Set, order: &[usize]) -> Check {
    let brain = Brain::of(history, view);
    let other = Brain::one_by_one(history, view, order);
    if (brain.counting(), brain.holding()) != (other.counting(), other.holding()) {
        return wrong(format!("another result in the order {order:?}"));
    }
    Ok(true)
}

/// Whoever is out has a reason, and nobody else has one. A cut that counts always holds.
pub fn the_rules_fit_together(history: &History, view: Set) -> Check {
    let brain = Brain::of(history, view);
    for signer in history.signers().filter(|s| brain.knows(*s)) {
        if brain.reasons(signer).is_empty() != brain.belongs(signer) {
            let name = history.signer_name(signer);
            return wrong(format!("the reasons why {name} is out don't fit"));
        }
    }
    let cuts = brain.counting().iter().filter(|c| history.is_cut(*c));
    let taken_back = cuts.collect::<Set>().without(brain.holding());
    if !taken_back.is_empty() {
        let names = changes(history, taken_back);
        return wrong(format!("{names} count, but are taken back"));
    }
    Ok(true)
}

/// The computers and kits of the person with which a thief signed something.
fn active_thieves(world: &World, here: Set) -> Set {
    let evil = world.evil.and(here).iter();
    let authors = evil.map(|change| world.history.change(change).by);
    authors.collect::<Set>().and(world.stolen)
}

/// Whether this cut names the thief, and nothing counts for it that a thief signed.
fn removes(world: &World, cut: usize, thief: Signer) -> bool {
    let history = &world.history;
    let last = history.last_for(cut, thief);
    last.is_some_and(|last| history.with_all_before(last).and(world.evil).is_empty())
}

/// Whether somebody honest undid this cut later: with a cut of their own that hits it, or something
/// through which its author was brought in. For that, they have to have seen it, or use a kit.
fn was_undone(world: &World, here: Set, cut: usize) -> bool {
    let history = &world.history;
    let hit = history.ground_of(cut, here).with(cut);
    let honest = here.without(world.evil).iter();
    honest.filter(|other| history.is_cut(*other)).any(|other| {
        let can = history.has_seen(other, cut) || history.is_kit(history.change(other).by);
        can && hit.iter().any(|change| history.hits(other, change))
    })
}

/// Whoever was removed never comes back, whatever arrives later and in whatever order, unless
/// somebody honest decides so. The same goes for the friends that they bring in, and for kits.
///
/// Whoever is honest has to remove every thief that did something, and must not let anything count
/// that a thief did. Otherwise the thief is still a member, and members can do everything.
pub fn the_removed_stay_out(world: &World, view: Set) -> Check {
    let history = &world.history;
    let brain = Brain::of(history, view);
    let here = brain.here();
    let was_removed = |thief: &Signer| {
        let mut honest = here.without(world.evil).iter();
        honest.any(|cut| removes(world, cut, *thief) && !was_undone(world, here, cut))
    };
    let active = active_thieves(world, here);
    if active.is_empty() || !active.iter().all(|thief| was_removed(&thief)) {
        return Ok(false);
    }
    let counting = brain.counting().and(world.evil);
    if !counting.is_empty() {
        let names = changes(history, counting);
        return wrong(format!("{names} count, although every thief was removed"));
    }
    let friends = world.thieves.without(world.stolen);
    let removed: Set = world.stolen.iter().filter(was_removed).collect();
    let back = brain.members().and(friends.or(removed));
    if !back.is_empty() {
        return wrong(format!("{} got in again", names(history, back)));
    }
    Ok(true)
}

/// "Whoever is out can only shut out. It can't let anybody in and can't take anything back."
///
/// So look at each change that nothing else has seen, and at what was true without it.
pub fn whoever_is_out_can_only_shut_out(history: &History, view: Set) -> Check {
    let after = Brain::of(history, view);
    let mut is_checked = false;
    for change in history.ends(after.here()).iter() {
        let before = Brain::of(history, after.here().without(Set::one(change)));
        if before.belongs(history.change(change).by) {
            continue;
        }
        is_checked = true;
        let name = history.name(change);
        if !after.members().is_part_of(before.members()) {
            return wrong(format!("{name} lets somebody in"));
        }
        if !before.holding().is_part_of(after.holding()) {
            return wrong(format!("{name} takes something back"));
        }
        if !after.counting().is_part_of(before.counting()) {
            return wrong(format!("{name} makes something count"));
        }
    }
    Ok(is_checked)
}

/// "A removal with a kit is final." If a kit that belongs has removed every thief, then nothing
/// that a thief signed has any effect, whatever it is and whenever it arrives.
pub fn a_kit_ends_a_quarrel(world: &World, view: Set) -> Check {
    let history = &world.history;
    let brain = Brain::of(history, view);
    let honest = brain.here().without(world.evil).iter();
    let with_a_kit = honest.filter(|change| {
        let by = history.change(*change).by;
        history.is_kit(by) && brain.belongs(by)
    });
    let with_a_kit: Set = with_a_kit.collect();
    let active = active_thieves(world, brain.here());
    let was_removed = |thief| with_a_kit.iter().any(|cut| removes(world, cut, thief));
    if active.is_empty() || !active.iter().all(was_removed) {
        return Ok(false);
    }
    nothing_evil_is_left(world, view)
}

fn nothing_evil_is_left(world: &World, view: Set) -> Check {
    let (history, brain) = (&world.history, Brain::of(&world.history, view));
    let effect = brain.counting().or(brain.holding()).and(world.evil);
    if !effect.is_empty() {
        let names = changes(history, effect);
        return wrong(format!("{names} still have an effect"));
    }
    let friends = brain.members().and(world.thieves.without(world.stolen));
    if !friends.is_empty() {
        return wrong(format!("{} still belong", names(history, friends)));
    }
    Ok(true)
}

/// "What ends a quarrel for sure is a kit that no cut names, or a device that no cut names and that
/// has seen everything, as long as no cut hits a change through which it was brought in."
///
/// So let each of them do it, and look whether that is the end.
pub fn a_quarrel_can_be_ended(world: &World) -> Check {
    let history = &world.history;
    let all = history.all();
    let active = active_thieves(world, all);
    let nobody_is_against = |history: &History, signer: Signer| {
        let all = history.all();
        let ground = all.iter().filter(|c| history.brings_in(*c, signer));
        let ground = ground.fold(Set::EMPTY, |ground, c| {
            ground.with(c).or(history.ground_of(c, all))
        });
        let hits = |cut| ground.iter().any(|change| history.hits(cut, change));
        let mut cuts = all.iter().filter(|c| history.is_cut(*c));
        !cuts.any(|cut| history.names_signer(cut, signer) || hits(cut))
    };
    let before_the_theft = |who| history.last_before(history.log(who), world.evil);
    let mut is_checked = false;
    for (computer, me) in world.computers.iter().enumerate() {
        let mut after = world.clone();
        after.computers[computer].view = all;
        for who in active.iter() {
            if history.is_kit(who) {
                let old = history.all_kits(all).into_iter();
                let old = old.map(|(kit, _)| (kit, before_the_theft(kit)));
                after.new_kit(computer, old.collect());
            } else {
                let last = before_the_theft(who);
                after.sign(computer, Act::Remove { who, last });
            }
        }
        // This also looks at what was just signed. "Then they take away the ground on which they
        // stand: their removal shuts out, but takes nothing back."
        if !active.is_empty() && nobody_is_against(&after.history, me.signer) {
            is_checked = true;
            nothing_evil_is_left(&after, after.history.all())?;
        }
    }
    // A kit can't remove other kits, but it does not have to know anything of the quarrel.
    let kit_is_stolen = active.iter().any(|thief| history.is_kit(thief));
    for kit in world.papers.without(world.stolen).iter() {
        if active.is_empty() || kit_is_stolen || !nobody_is_against(history, kit) {
            continue;
        }
        is_checked = true;
        let mut after = world.clone();
        let brings_it_in = all.iter().find(|c| history.brings_in(*c, kit));
        after.computers[0].view = history.with_past(brings_it_in.into_iter().collect());
        for who in active.iter() {
            let last = before_the_theft(who);
            after.sign_as(0, kit, Act::Remove { who, last });
        }
        nothing_evil_is_left(&after, after.history.all())?;
    }
    Ok(is_checked)
}

/// "New files are only encrypted with a key that is *clean*, which means that nobody who is out can
/// have got it from one of the others." This looks at what the honest computers really gave away.
pub fn nobody_who_is_out_has_a_clean_key(world: &World, view: Set) -> Check {
    let history = &world.history;
    let brain = Brain::of(history, view);
    let clean = brain.clean_keys();
    let mut is_checked = false;
    for given in &world.hand_overs {
        if !clean.contains(given.key) || !given.view.is_part_of(brain.here()) {
            continue;
        }
        is_checked = true;
        let out = given.to.without(brain.members());
        // Whoever has a key can announce it once more. So a thief who still is a member can make a
        // key look clean that somebody got because of another announcement. That does no harm: a
        // member can give every key to everybody anyway.
        let then = Brain::of(history, given.view).announcements(given.key);
        let is_the_same = !then.and(brain.announcements(given.key)).is_empty();
        let a_thief_is_a_member = !brain.members().and(world.thieves).is_empty();
        let is_excused = given.key != FIRST_KEY && !is_the_same && a_thief_is_a_member;
        if !out.is_empty() && !is_excused {
            let names = names(history, out);
            return wrong(format!("{names} got the clean vault key {}", given.key));
        }
    }
    Ok(is_checked)
}

/// The same for everything that a computer can have known when it gave a key away. This is for
/// histories in which nobody announces a key twice.
pub fn no_clean_key_can_be_in_wrong_hands(
    history: &History,
    parts: impl Iterator<Item = Set>,
) -> Check {
    let brain = Brain::of(history, history.all());
    let clean = brain.clean_keys();
    let mut is_checked = false;
    for part in parts.filter(|_| !clean.is_empty()) {
        let then = Brain::of(history, part);
        for key in clean.iter().filter(|key| then.is_key(*key)) {
            is_checked = true;
            let out = then.members().without(brain.members());
            if !out.is_empty() {
                let names = names(history, out);
                return wrong(format!("{names} can have the clean vault key {key}"));
            }
        }
    }
    Ok(is_checked)
}

/// "A thief can't make the others renew their keys again and again with removals that change
/// nothing." This is about two moments at which everybody had heard of everything. In between, a
/// thief who is out signed something. One who still belongs could also add somebody and remove them
/// again, as often as they like.
pub fn new_keys_have_a_reason(before: &World, after: &World) -> Check {
    let new = after.history.all().without(before.history.all());
    let members = |world: &World| Brain::of(&world.history, world.history.all()).members();
    let (then, now) = (members(before), members(after));
    let mut evil = new.and(after.evil).iter();
    let is_out = |change| !then.contains(after.history.change(change).by);
    let keys = new.without(after.evil);
    if keys.is_empty() || !evil.all(is_out) {
        return Ok(false);
    }
    if now == then {
        let keys = changes(&after.history, keys);
        return wrong(format!("{keys} announce new keys, but nobody was shut out"));
    }
    Ok(true)
}

/// If everybody has always heard of everything, the last word about each signer is what is true.
pub fn everybody_gets_what_they_ask_for(history: &History) -> Check {
    let mut expected = Set::one(FIRST_DEVICE).with(FIRST_KIT);
    for change in history.all().iter() {
        expected = match &history.change(change).act {
            Act::Add(who) => expected.with(*who),
            Act::Remove { who, .. } => expected.without(Set::one(*who)),
            Act::NewKit { kit, old } => {
                let old: Set = old.iter().map(|(who, _)| *who).collect();
                expected.without(old).with(*kit)
            }
            _ => expected,
        };
    }
    let brain = Brain::of(history, history.all());
    if brain.members() != expected {
        let names = [names(history, expected), names(history, brain.members())];
        return wrong(format!("{} should belong, not {}", names[0], names[1]));
    }
    if !brain.contested().is_empty() {
        return wrong("somebody is contested");
    }
    Ok(true)
}

/// Everything counts that anybody ever signed.
pub fn nothing_is_lost(history: &History) -> Check {
    let brain = Brain::of(history, history.all());
    let lost = history.all().without(brain.counting());
    if !lost.is_empty() {
        return wrong(format!("{} got lost", changes(history, lost)));
    }
    Ok(true)
}
