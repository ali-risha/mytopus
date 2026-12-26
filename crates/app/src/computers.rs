//! The person's computers: adding one, and removing one that was lost.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use mytopus_core::ids::DeviceId;
use mytopus_core::keys::SecretKey;
use mytopus_core::membership::{Event, Membership};
use mytopus_core::op::{Action, Heads};
use mytopus_core::pairing::{Guest, Invitation, Refusal, VALID_MS};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{SetupError, keep_keys_of, kit_fits};
use mytopus_core::store::{Store, StoreError, What, now_ms};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::brain::{Access, check_member};
use crate::config::{Alarm, Config, KnownKeys, Status};
use crate::copy::Told;
use crate::error::{Answer, ApiError, Code};
use crate::kit::{qr, read_key};
use crate::{Inner, hold};

/// How often the work in the background looks for a no on the new computer, and how long it waits
/// after a problem.
const WATCH_EVERY: Duration = Duration::from_secs(10);
const WATCH_LATER: Duration = Duration::from_secs(60);
/// How long the person waits until the other computer knows about a no.
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Debug, Serialize)]
pub(crate) struct Computers {
    computers: Vec<Computer>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Computer {
    pub id: String,
    name: String,
    this: bool,
    added: i64,
    /// Nothing for the computer that began the brain.
    added_by: Option<Doer>,
    last_seen: Option<i64>,
    /// It does not belong to the brain any more.
    pub removed: bool,
    removed_by: Option<Doer>,
    /// It is only out because of a computer that is out as well. So the person has to say which of
    /// them is still theirs.
    pub contested: bool,
}

/// A computer or a recovery kit that has done something, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Doer {
    pub id: String,
    /// Nothing for a recovery kit.
    pub name: Option<String>,
    pub at: i64,
}

impl Doer {
    pub fn of(membership: &Membership, event: &Event) -> Self {
        let member = membership.members.get(&event.by);
        Self {
            id: event.by.to_string(),
            name: member.map(|member| member.name.clone()),
            at: event.at,
        }
    }
}

/// A question about removing a computer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LookRequest {
    id: String,
    #[serde(default)]
    since: Option<i64>,
    #[serde(default)]
    back: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveRequest {
    id: String,
    /// What it did from this time on does not count, by its own clock.
    #[serde(default)]
    since: Option<i64>,
    /// Computers that it has shut out and that still belong to the person.
    #[serde(default)]
    back: Vec<String>,
    /// The recovery kit. If this computer is shut out itself, only the kit can remove another one.
    #[serde(default)]
    key: Option<Zeroizing<String>>,
}

/// What a computer has done to others, and what would follow if it was removed.
#[derive(Debug, Serialize)]
pub(crate) struct Deeds {
    /// Computers that it has let in and that are not removed.
    added: Vec<Touched>,
    /// Computers that it has removed.
    removed: Vec<Touched>,
    /// When it made recovery kits that are not replaced.
    kits: Vec<i64>,
    /// So many of its other changes would not count any more.
    changes: usize,
    /// These would be out as well, and these would belong to the brain again.
    out: Vec<Named>,
    back: Vec<Named>,
    /// Who can remove it from here: `this` computer or a `kit`. If nobody can, only a new brain
    /// helps.
    by: Option<&'static str>,
}

/// A computer to which another one has done something, and when.
#[derive(Debug, Serialize)]
struct Touched {
    id: String,
    name: String,
    at: i64,
}

#[derive(Debug, Serialize)]
struct Named {
    id: String,
    name: String,
}

/// What the person says about a computer that is to be removed.
struct Removal {
    id: DeviceId,
    since: Option<i64>,
    back: BTreeSet<DeviceId>,
}

impl Removal {
    fn new(store: &Store, id: &str, since: Option<i64>, back: &[String]) -> Answer<Self> {
        let find = |id: &String| {
            let id = DeviceId::parse(id);
            let id = id.filter(|id| store.state().membership.members.contains_key(id));
            id.ok_or_else(ApiError::not_found)
        };
        let removal = Self {
            id: find(&id.to_owned())?,
            since,
            back: back.iter().map(find).collect::<Answer<_>>()?,
        };
        if removal.id == *store.me() {
            return Err(ApiError::new(
                Code::NotAllowed,
                "This is the computer you are using right now.",
            )
            .hint("Remove it from another one of your computers."));
        }
        Ok(removal)
    }

    /// The last changes of this computer that count after it.
    fn last(&self, store: &Store, signer: &DeviceId) -> Heads {
        let mut keep: Vec<&DeviceId> = self.back.iter().collect();
        keep.extend([store.me(), signer]);
        let until = self.since.map(|time| time.saturating_sub(1));
        store.last_to_count(&self.id, until, &keep)
    }

    /// Everything that has to be signed for it. Nobody comes in again who is not in `back`.
    fn actions(&self, store: &Store, signer: &DeviceId) -> Vec<Action> {
        let first = Action::DeviceRemove {
            device: self.id.clone(),
            last: self.last(store, signer),
        };
        store.removals(signer, first, &self.back)
    }

    /// Whether it is out already, and nobody else would come in or go out.
    fn is_done(&self, store: &Store, after: &Membership) -> bool {
        let now = &store.state().membership;
        self.since.is_none()
            && now.is_out(&self.id)
            && !now.is_contested(&self.id)
            && KnownKeys::all_of(after) == KnownKeys::all_of(now)
    }

    /// With this, the person must not shut out themself.
    fn check(&self, store: &Store, signer: &DeviceId, after: &Membership) -> Answer<()> {
        let me = store.me();
        let message = if !after.belongs(me) && store.state().membership.belongs(me) {
            "This computer was let in after that time, so it would be shut out as well."
        } else if !after.belongs(signer) {
            "Your recovery kit was made after that time, so it would not work any more."
        } else {
            return Ok(());
        };
        let hint = match self.since {
            Some(_) => "Nothing was changed. Choose a later time.",
            None => "Nothing was changed. Remove it on another one of your computers.",
        };
        Err(ApiError::new(Code::NotAllowed, message).hint(hint))
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct ShownCode {
    code: String,
    qr: String,
    until: i64,
}

/// How it goes with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum How {
    /// No computer has used it yet.
    Waiting,
    /// The person has to compare the numbers.
    Asking,
    /// The other computer belongs to the brain now.
    Done,
    /// Somebody said no, and nothing was shared.
    Refused,
    /// Somebody said no when the other computer had been let in already. It is shut out again.
    Withdrawn,
    Expired,
}

#[derive(Debug, Serialize)]
pub(crate) struct AddState {
    state: How,
    /// It comes from the other side, so nobody sees it before the numbers were compared.
    name: Option<String>,
    /// The number that the other computer has to show as well.
    check: Option<String>,
}

/// What the person says after they have compared the numbers of both computers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Compared {
    pub yes: bool,
    /// The number that they have seen.
    #[serde(default)]
    pub check: Option<String>,
}

/// Another computer may join with a code. Whoever holds this may wait for the storage.
pub(crate) struct Adding {
    invitation: Invitation,
    talk: Arc<Talk>,
    /// When the work in the background looks at it again.
    next_look: Instant,
    /// There is nothing left to do.
    is_finished: bool,
}

/// The part of it that a no needs at once, even while a yes is still busy with the storage.
pub(crate) struct Talk {
    remote: Box<dyn Remote>,
    until: i64,
    /// Only ever held for a moment. Never use the brain or the storage in the meantime.
    progress: Mutex<Progress>,
}

#[derive(Clone)]
struct Progress {
    how: How,
    guest: Option<(Guest, Refusal)>,
}

impl Talk {
    fn progress(&self) -> Progress {
        hold(&self.progress).clone()
    }

    fn state(&self) -> AddState {
        let Progress { how, guest } = self.progress();
        let guest = guest.map(|(guest, _)| guest);
        let was_in = matches!(how, How::Done | How::Withdrawn);
        AddState {
            state: how,
            name: guest
                .as_ref()
                .filter(|_| was_in)
                .map(|guest| guest.name().to_owned()),
            check: guest.filter(|_| how == How::Asking).map(|g| g.number()),
        }
    }

    /// If no computer has used the code yet, from now on none can. Says how it was going.
    fn no(&self) -> Progress {
        let mut progress = hold(&self.progress);
        if progress.how == How::Waiting {
            progress.how = How::Refused;
        }
        progress.clone()
    }

    /// It ends like this if it has not ended yet.
    fn end(&self, end: How) {
        let mut progress = hold(&self.progress);
        if matches!(progress.how, How::Waiting | How::Asking | How::Done) {
            progress.how = end;
        }
    }
}

/// Let the other computer know about a no. The no counts in any case, but this can take a while or
/// fail. So wait only for a moment, and then go on trying in the background until this time.
pub(crate) fn pass_on(until: i64, tell: impl Fn() -> bool + Send + 'static) {
    let (arrived, wait) = mpsc::channel();
    let work = move || {
        let mut pause = Duration::from_secs(2);
        while !tell() && now_ms() < until {
            thread::sleep(pause);
            pause = (pause * 2).min(WATCH_LATER);
        }
        // Mostly nobody waits any more.
        let _ = arrived.send(());
    };
    // Without this thread, the other computer waits until the code is over.
    if thread::Builder::new().spawn(work).is_ok() {
        let _ = wait.recv_timeout(PATIENCE);
    }
}

/// All computers that ever belonged to the brain, the present ones first.
pub(crate) fn computers_of(store: &Store) -> Vec<Computer> {
    let mut seen: BTreeMap<&DeviceId, i64> = BTreeMap::new();
    for entry in store.entries() {
        let last = seen.entry(&entry.op.dev).or_insert(entry.op.at);
        *last = entry.op.at.max(*last);
    }
    let me = store.me();
    let membership = &store.state().membership;
    let doer = |event| Doer::of(membership, event);
    let members = membership.members.iter();
    let mut computers: Vec<Computer> = members
        .map(|(id, member)| Computer {
            id: id.to_string(),
            name: member.name.clone(),
            this: id == me,
            added: member.added.at,
            added_by: Some(&member.added)
                .filter(|added| added.change.is_some())
                .map(doer),
            last_seen: if id == me {
                Some(now_ms())
            } else {
                seen.get(id).copied()
            },
            removed: !member.out.is_empty(),
            removed_by: member.out.first().map(|reason| doer(&reason.by)),
            contested: membership.is_contested(id),
        })
        .collect();
    computers.sort_by_key(|c| (c.removed, !c.contested, !c.this, c.added));
    computers
}

impl Inner {
    pub(crate) fn computers_list(&self) -> Answer<Computers> {
        self.with_any(&mut hold(&self.brain), |brain| {
            Ok(Computers {
                computers: computers_of(brain.store),
            })
        })
    }

    /// What the person has to know before they remove a computer. Nothing changes.
    pub(crate) fn computers_look(&self, request: LookRequest) -> Answer<Deeds> {
        let LookRequest { id, since, back } = request;
        self.with_any(&mut hold(&self.brain), |brain| {
            let store = &*brain.store;
            let removal = Removal::new(store, &id, since, &back)?;
            Ok(deeds_of(store, &removal))
        })
    }

    pub(crate) fn computers_add_start(&self) -> Answer<ShownCode> {
        self.show_code(VALID_MS)
    }

    fn show_code(&self, time: i64) -> Answer<ShownCode> {
        let (config, key) =
            self.brain(|brain| Ok((brain.config.clone(), brain.store.key().clone())))?;
        let remote = self.remote(&config)?;
        // The new computer needs a complete copy, so bring it up to date in the meantime.
        self.signal.copy_now();
        let invitation = Invitation::new(&*remote, key)?.valid_for(time);
        let code = invitation.code().show();
        let answer = ShownCode {
            qr: qr(&code),
            code: code.to_string(),
            until: invitation.until(),
        };
        let talk = Arc::new(Talk {
            remote,
            until: invitation.until(),
            progress: Mutex::new(Progress {
                how: How::Waiting,
                guest: None,
            }),
        });
        let mut all = hold(&self.adding);
        // Nobody sees the number of the last one any more.
        if let Some(Err(error)) = all.last_mut().map(|last| self.give_up(last)) {
            invitation.clean_up(&*talk.remote);
            return Err(error);
        }
        all.push(Adding {
            invitation,
            talk: Arc::clone(&talk),
            next_look: Instant::now(),
            is_finished: false,
        });
        *hold(&self.added) = Some(talk);
        Ok(answer)
    }

    pub(crate) fn computers_add_status(&self) -> Answer<AddState> {
        let talk = hold(&self.added).clone().ok_or_else(no_code)?;
        // If somebody else has it, they are asking the storage or letting the computer in right
        // now.
        if let Ok(mut all) = self.adding.try_lock()
            && let Some(adding) = all.last_mut().filter(|a| Arc::ptr_eq(&a.talk, &talk))
        {
            let result = self.look_at(adding);
            if talk.progress().how != How::Done {
                result?;
            }
        }
        Ok(talk.state())
    }

    /// What the person says after they have compared the numbers. The answer says how it is then,
    /// because the person can say no on the other computer at the same time.
    pub(crate) fn computers_add_answer(&self, answer: Compared) -> Answer<AddState> {
        let talk = hold(&self.added).clone().ok_or_else(no_code)?;
        if answer.yes {
            self.let_in(&talk, answer.check.as_deref())?;
        } else {
            self.say_no(&talk)?;
        }
        Ok(talk.state())
    }

    /// The person said no, or went away while the code was on the screen. Both end the code.
    fn say_no(&self, talk: &Arc<Talk>) -> Answer<()> {
        match talk.no() {
            Progress {
                how: How::Asking | How::Done,
                guest: Some((_, refusal)),
            } => self.turn_away(talk, refusal, How::Refused),
            Progress { guest: None, .. } => {
                // If somebody else has it, they see that it has ended as soon as they are done.
                if let Ok(mut all) = self.adding.try_lock()
                    && let Some(adding) = all.last_mut().filter(|a| Arc::ptr_eq(&a.talk, talk))
                {
                    self.give_up(adding)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The person said yes. If this does not work, the question is still open.
    fn let_in(&self, talk: &Arc<Talk>, check: Option<&str>) -> Answer<()> {
        let mut all = hold(&self.adding);
        let adding = all.last_mut().filter(|a| Arc::ptr_eq(&a.talk, talk));
        let Some(adding) = adding else {
            return Ok(()); // It has ended.
        };
        // Maybe the person has just said no on the other computer.
        self.look_at(adding)?;
        let (guest, refusal) = match talk.progress() {
            Progress {
                how: How::Asking,
                guest: Some(guest),
            } => guest,
            Progress {
                how: How::Waiting, ..
            } => return check_number(check, None),
            _ => return Ok(()),
        };
        check_number(check, Some(guest.number()))?;
        // The work in the background may be using the storage right now.
        let mut tries = 0;
        let result = loop {
            let invitation = &adding.invitation;
            let result = self
                .own_brain(|brain| Ok(invitation.accept(brain.store, brain.ring, &*talk.remote)))?;
            let is_busy = matches!(result, Err(SetupError::Store(StoreError::Busy)));
            if !is_busy || refusal.is_said() || tries == 60 {
                break result;
            }
            tries += 1;
            thread::sleep(Duration::from_millis(500));
        };
        match result {
            Ok(()) => {
                self.person_knows(|known| {
                    known.computers.insert(guest.id());
                });
                let mut progress = hold(&talk.progress);
                if !refusal.is_said() {
                    progress.how = How::Done;
                    self.signal.changed();
                    return Ok(());
                }
            }
            // Somebody said no in the meantime, or removed it on another computer.
            Err(SetupError::NotLetIn) => {}
            Err(_) if refusal.is_said() => {}
            Err(error) => return Err(error.into()),
        }
        self.turn_away(talk, refusal, How::Refused)
    }

    /// See whether the other computer has said something new, and do what follows from that.
    fn look_at(&self, adding: &mut Adding) -> Answer<()> {
        let Adding {
            invitation, talk, ..
        } = adding;
        let remote = &*talk.remote;
        let is_over = invitation.is_over();
        let Progress { how, guest } = talk.progress();
        let Some((_, refusal)) = guest else {
            if is_over || how != How::Waiting {
                return self.give_up(adding);
            }
            let guest = invitation.guest(remote)?.cloned();
            let Some((guest, refusal)) = guest.zip(invitation.refusal().cloned()) else {
                return Ok(());
            };
            let mut progress = hold(&talk.progress);
            progress.guest = Some((guest, refusal.clone()));
            if progress.how == How::Waiting {
                progress.how = How::Asking;
                return Ok(());
            }
            drop(progress);
            // The person has said no in the meantime.
            return self.turn_away(talk, refusal, How::Refused);
        };
        if !matches!(how, How::Asking | How::Done) {
            // Until then, the other computer can still be looking for the answer.
            if now_ms() > talk.until + VALID_MS {
                invitation.clean_up(remote);
                adding.is_finished = true;
            }
        } else if refusal.is_said() {
            // It could not be written down before.
            self.turn_away(talk, refusal, How::Refused)?;
        } else if is_over && how == How::Asking {
            // A yes can have failed halfway.
            self.turn_away(talk, refusal, How::Expired)?;
        } else if !is_over && invitation.is_stopped(remote)? {
            self.shut_out(talk, &refusal, How::Refused)?;
            // The other computer knows about it.
            invitation.clean_up(remote);
            adding.is_finished = true;
        } else if how == How::Done && (is_over || !invitation.is_open(remote)?) {
            // The other computer removes the messages once it has the brain.
            adding.is_finished = true;
        }
        Ok(())
    }

    /// Nobody uses this code any more.
    fn give_up(&self, adding: &mut Adding) -> Answer<()> {
        let Progress { how, guest } = adding.talk.progress();
        match (how, guest) {
            (How::Asking, Some((_, refusal))) => {
                self.turn_away(&adding.talk, refusal, How::Refused)?;
            }
            (_, None) if !adding.is_finished => {
                adding.invitation.clean_up(&*adding.talk.remote);
                adding.talk.end(How::Expired);
                adding.is_finished = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// Shut the other computer out, and let it know. Without a yes from before, it `end`s like
    /// this.
    fn turn_away(&self, talk: &Arc<Talk>, refusal: Refusal, end: How) -> Answer<()> {
        self.shut_out(talk, &refusal, end)?;
        let talk = Arc::clone(talk);
        pass_on(talk.until + VALID_MS, move || {
            refusal.tell(&*talk.remote).is_ok()
        });
        Ok(())
    }

    fn shut_out(&self, talk: &Talk, refusal: &Refusal, end: How) -> Answer<()> {
        // First of all, so that a yes that is still on its way does not get any further.
        refusal.say();
        let was_in = self.brain(|brain| Ok(refusal.shut_out(brain.store)?))?;
        if was_in {
            if let Some((guest, _)) = talk.progress().guest {
                self.person_knows(|known| {
                    known.computers.remove(&guest.id());
                });
            }
            // Everybody else has to hear of it soon.
            self.signal.copy_now();
            hold(&talk.progress).how = How::Withdrawn;
        } else {
            talk.end(end);
        }
        Ok(())
    }

    /// A no on the new computer also counts when nobody looks at this one any more. The work in
    /// the background calls this again and again.
    pub(crate) fn watch_guests(&self, at_once: bool) {
        let Ok(mut all) = self.adding.try_lock() else {
            return;
        };
        let now = Instant::now();
        for adding in all.iter_mut().filter(|a| at_once || a.next_look <= now) {
            let before = adding.talk.progress();
            // As long as nobody looks at the number, no computer may ask.
            if before.how == How::Waiting && !adding.invitation.is_over() {
                continue;
            }
            adding.next_look = now
                + match self.look_at(adding) {
                    Ok(()) => WATCH_EVERY,
                    Err(_) => WATCH_LATER,
                };
            self.tell_if_withdrawn(before.how, &adding.talk);
        }
        all.retain(|adding| !adding.is_finished);
    }

    /// The person has to hear that a computer was in for a moment, also when they don't look at
    /// the page any more.
    fn tell_if_withdrawn(&self, before: How, talk: &Talk) {
        let Progress { how, guest } = talk.progress();
        if before != How::Withdrawn
            && how == How::Withdrawn
            && let Some((guest, _)) = guest
        {
            let alarm = Alarm::Withdrawn(guest.name().to_owned());
            let _ = Status::change(&self.places.home, |status| status.alarms.insert(alarm));
        }
    }

    /// This program ends, and with it every code. Without a yes that has arrived, that is a no.
    /// Otherwise the other computer would wait for a long time, or stay in the list although it
    /// never got the brain.
    pub(crate) fn leave_codes(&self) {
        let added = hold(&self.added).clone();
        if let Some(talk) = added {
            let before = talk.progress().how;
            if before != How::Done {
                let _ = self.say_no(&talk);
                self.tell_if_withdrawn(before, &talk);
            }
        }
        let joining = hold(&self.join_talk).clone();
        if let Some(talk) = joining {
            // If the brain has its place here already, this changes nothing.
            let _ = self.stop_joining(&talk);
        }
    }

    /// The computer that the person is adding at the moment, if it is or could be a part of the
    /// brain already.
    pub(crate) fn present_guest(&self) -> Option<DeviceId> {
        let Progress { how, guest } = hold(&self.added).as_ref()?.progress();
        let is_present = matches!(how, How::Asking | How::Done);
        guest.filter(|_| is_present).map(|(guest, _)| guest.id())
    }

    pub(crate) fn computers_remove(&self, request: RemoveRequest) -> Answer<Told> {
        let RemoveRequest {
            id,
            since,
            back,
            key,
        } = request;
        let kit = key.map(|typed| read_key(&typed)).transpose()?;
        let told = self.with_any(&mut Access::new(&self.places.home), |brain| {
            let removal = Removal::new(brain.store, &id, since, &back)?;
            self.change_members(brain, |brain| {
                self.shut_out_by(brain.store, &removal, kit.as_ref())?;
                if let Some(kit) = &kit {
                    // If this does not work, then only what was saved here is certain to be here.
                    // The others write the rest again, as soon as they have heard of the removal.
                    let remote = self.remote(&brain.config)?;
                    let _ = keep_keys_of(kit, brain.store, brain.ring, &*remote);
                }
                Ok(())
            })
        })?;
        self.signal.copy_now();
        Ok(told)
    }

    /// Sign with the recovery kit if there is one, and with this computer otherwise.
    fn shut_out_by(
        &self,
        store: &mut Store,
        removal: &Removal,
        kit: Option<&SecretKey>,
    ) -> Answer<()> {
        let signer = match kit {
            None => {
                check_member(store)?;
                store.me().clone()
            }
            Some(kit) if kit_fits(store, kit) => kit.public().kit_id(),
            Some(_) => {
                let message = "This recovery kit does not belong to your brain, or it was \
                               replaced.";
                return Err(
                    ApiError::new(Code::Wrong, message).hint("Check whether you have a newer one.")
                );
            }
        };
        let before = store.write(|w| {
            let store = w.store();
            let before = store.state().membership.clone();
            let actions = removal.actions(store, &signer);
            let after = store.preview_all(&signer, &actions);
            if removal.is_done(store, &after) {
                return Ok(before);
            }
            removal.check(store, &signer, &after)?;
            for action in actions {
                match kit {
                    Some(kit) => w.add_as(kit, action)?,
                    None => w.add(action)?,
                };
            }
            Ok::<_, ApiError>(before)
        })?;
        let after = &store.state().membership;
        self.person_knows(|known| {
            known.learn(&before, after);
            // It could have been out already, for example because of a quarrel.
            known.computers.remove(&removal.id);
        });
        Ok(())
    }

    /// The person has just done something here that changes who can open the brain, so this computer
    /// does not have to tell them.
    fn person_knows(&self, what: impl FnOnce(&mut KnownKeys)) {
        let _ = Config::change(&self.places.home, |config| {
            config.known_keys.as_mut().map(what);
        });
    }
}

fn deeds_of(store: &Store, removal: &Removal) -> Deeds {
    let membership = &store.state().membership;
    let name = |id: &DeviceId| {
        let member = membership.members.get(id);
        member.map(|member| member.name.clone()).unwrap_or_default()
    };
    let is_open = |id: &DeviceId| membership.belongs(id) || membership.is_contested(id);
    let kit = membership.valid_kits().map(|(id, _)| id).next();
    let (by, signer) = match kit {
        _ if membership.belongs(store.me()) => (Some("this"), store.me()),
        Some(kit) => (Some("kit"), kit),
        None => (None, store.me()),
    };
    let last = removal.last(store, signer);
    let mut deeds = Deeds {
        added: Vec::new(),
        removed: Vec::new(),
        kits: Vec::new(),
        changes: store.deeds(&removal.id, &last).others,
        out: Vec::new(),
        back: Vec::new(),
        by,
    };
    // Each of them only once, with the last time.
    let mut touched: BTreeMap<(bool, DeviceId), i64> = BTreeMap::new();
    for deed in store.deeds(&removal.id, &Heads::new()).members {
        match deed.what {
            What::Added(id) if is_open(&id) => touched.insert((true, id), deed.event.at),
            What::Removed(id) if id != removal.id && membership.is_out(&id) => {
                touched.insert((false, id), deed.event.at)
            }
            What::NewKit(id) if is_open(&id) => {
                deeds.kits.push(deed.event.at);
                None
            }
            _ => None,
        };
    }
    for ((is_added, id), at) in touched {
        let list = match is_added {
            true => &mut deeds.added,
            false => &mut deeds.removed,
        };
        list.push(Touched {
            name: name(&id),
            id: id.to_string(),
            at,
        });
    }
    if by.is_some() {
        let after = store.preview_all(signer, &removal.actions(store, signer));
        let [now, after] = [membership, &after].map(|m| KnownKeys::all_of(m).computers);
        let named = |id: &DeviceId| Named {
            id: id.to_string(),
            name: name(id),
        };
        let out = now.difference(&after).filter(|id| **id != removal.id);
        deeds.out = out.map(named).collect();
        deeds.back = after.difference(&now).map(named).collect();
    }
    deeds
}

/// A yes only counts for the number that the person has really seen.
pub(crate) fn check_number(seen: Option<&str>, right: Option<String>) -> Answer<()> {
    if seen.is_some() && seen == right.as_deref() {
        return Ok(());
    }
    Err(
        ApiError::new(Code::Changed, "This is not the number that is shown now.")
            .hint("Compare the numbers on both computers once more."),
    )
}

fn no_code() -> ApiError {
    ApiError::new(Code::Changed, "This code can't be used any more.")
        .hint("Start again to get a new code.")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use mytopus_agents::{Machine, Os};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::{App, Known, Places};

    struct Pc {
        app: App,
        _dir: TempDir,
    }

    impl Pc {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("home");
            fs::create_dir(&home).unwrap();
            // Never touch the real keychain.
            fs::write(home.join("keychain"), "file\n").unwrap();
            fs::write(dir.path().join("program"), "the program").unwrap();
            let places = Places {
                home,
                brain: dir.path().join("Mytopus"),
                machine: Machine {
                    os: Os::Linux,
                    home: dir.path().into(),
                    vars: BTreeMap::new(),
                },
                program: dir.path().join("program"),
            };
            let nobody = Known {
                connectors: Vec::new(),
                readers: Vec::new(),
            };
            let app = App::with_agents(places, nobody);
            Self { app, _dir: dir }
        }

        fn ask(&self, method: &str, params: Value) -> Value {
            self.app.call(method, params).unwrap()
        }

        /// How it goes with the code: the state on the old computer.
        fn state(&self) -> Value {
            self.ask("computers.add_status", json!({}))["state"].clone()
        }
    }

    fn messages(storage: &Path) -> usize {
        fs::read_dir(storage.join("pair")).unwrap().count()
    }

    /// The storage goes away right after something was changed.
    #[test]
    fn it_is_honest_when_the_others_do_not_know_yet() {
        let storage = tempfile::tempdir().unwrap();
        let [folder, aside] = ["drive", "aside"].map(|name| storage.path().join(name));
        fs::create_dir(&folder).unwrap();
        let desk = Pc::new();
        desk.ask("setup.create", json!({"computer_name": "Desk"}));
        let inner = &desk.app.inner;
        let change = |work: &dyn Fn()| {
            let told = inner.own_brain(|brain| {
                inner.change_members(brain, |_| {
                    work();
                    Ok(())
                })
            });
            told.map(|told| told.told)
        };
        // Without a copy, there is nobody else.
        assert!(change(&|| ()).unwrap());
        let place = json!({"type": "folder", "path": folder});
        desk.ask("copy.set", json!({"place": place}));
        assert!(change(&|| ()).unwrap());
        assert!(!change(&|| fs::rename(&folder, &aside).unwrap()).unwrap());
        let refused = change(&|| panic!("the storage is not there")).unwrap_err();
        assert_eq!(refused.code, Code::Offline);
        assert!(refused.hint.unwrap().starts_with("Nothing was changed, "));
    }

    /// The tests in `tests/computers.rs` can't wait for half an hour.
    #[test]
    fn a_code_ends_after_a_while() {
        let storage = tempfile::tempdir().unwrap();
        let place = json!({"type": "folder", "path": storage.path()});
        let desk = Pc::new();
        desk.ask("setup.create", json!({"computer_name": "Desk"}));
        desk.ask("copy.set", json!({"place": place}));
        desk.app.work_once();
        let computers = || desk.ask("computers.list", json!({}))["computers"].clone();

        // Nobody has used it.
        desk.app.inner.show_code(-1).unwrap();
        assert_eq!(messages(storage.path()), 1);
        assert_eq!(desk.state(), "expired");
        assert_eq!(messages(storage.path()), 0);

        // The person looks at the number for too long, and says yes then.
        for is_looking in [true, false] {
            let time = 4_000;
            let code = desk.app.inner.show_code(time).unwrap().code;
            let start = Instant::now();
            let laptop = Pc::new();
            let request = json!({"code": code, "place": place, "computer_name": "Laptop"});
            laptop.ask("setup.join_start", request);
            let joining = || laptop.ask("setup.join_status", json!({}));
            joining();
            let check = desk.ask("computers.add_status", json!({}))["check"].clone();
            assert_eq!(joining()["check"], check);
            let yes = json!({"yes": true, "check": check});
            laptop.ask("setup.join_answer", yes.clone());
            assert!(check.is_string(), "this took longer than the code is valid");
            thread::sleep(Duration::from_millis(time as u64 + 50).saturating_sub(start.elapsed()));
            if !is_looking {
                desk.app.work_once();
            }
            let end = desk.ask("computers.add_answer", yes);
            assert_eq!(
                end,
                json!({"state": "expired", "name": null, "check": null})
            );
            assert_eq!(desk.state(), "expired");
            // Nobody has to wait there.
            assert_eq!(joining()["state"], "refused");
            assert_eq!(computers().as_array().unwrap().len(), 1);
        }
    }
}
