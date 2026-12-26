//! The person's computers: adding one, and removing one that was lost.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use mytopus_core::ids::DeviceId;
use mytopus_core::pairing::{Guest, Invitation, Refusal, VALID_MS};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{SetupError, remove_computer};
use mytopus_core::store::{Store, StoreError, now_ms};
use serde::{Deserialize, Serialize};

use crate::brain::check_heard;
use crate::config::{Alarm, Config, Status};
use crate::error::{Answer, ApiError, Code};
use crate::kit::qr;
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
    id: String,
    name: String,
    this: bool,
    added: i64,
    last_seen: Option<i64>,
    pub removed: bool,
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
    let members = store.state().membership.members.iter();
    let mut computers: Vec<Computer> = members
        .map(|(id, member)| Computer {
            id: id.to_string(),
            name: member.name.clone(),
            this: id == me,
            added: member.added,
            last_seen: if id == me {
                Some(now_ms())
            } else {
                seen.get(id).copied()
            },
            removed: member.cut.is_some(),
        })
        .collect();
    computers.sort_by_key(|c| (c.removed, !c.this, c.added));
    computers
}

impl Inner {
    pub(crate) fn computers_list(&self) -> Answer<Computers> {
        self.brain(|brain| {
            Ok(Computers {
                computers: computers_of(brain.store),
            })
        })
    }

    pub(crate) fn computers_add_start(&self) -> Answer<ShownCode> {
        self.show_code(VALID_MS)
    }

    fn show_code(&self, time: i64) -> Answer<ShownCode> {
        let (config, key) = self.brain(|brain| {
            check_heard(brain.store)?;
            Ok((brain.config.clone(), brain.store.key().clone()))
        })?;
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
                // The person knows about it, so this computer does not have to tell them.
                let _ = Config::change(&self.places.home, |config| {
                    if let Some(known) = &mut config.known_keys {
                        known.computers.insert(guest.id());
                    }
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

    pub(crate) fn computers_remove(&self, id: &str) -> Answer<()> {
        let id = DeviceId::parse(id).ok_or_else(ApiError::not_found)?;
        self.own_brain(|brain| {
            if id == *brain.store.me() {
                return Err(ApiError::new(
                    Code::NotAllowed,
                    "This is the computer you are using right now.",
                )
                .hint("Remove it from another one of your computers."));
            }
            let members = &brain.store.state().membership.members;
            let member = members.get(&id).ok_or_else(ApiError::not_found)?;
            if member.cut.is_some() {
                return Ok(());
            }
            if brain.config.place.is_some() {
                // Take in what it has changed so far. If the storage can't be reached, go on:
                // a stolen computer has to be shut out now.
                let _ = self.bring_copy_up_to_date(brain);
            }
            check_heard(brain.store)?;
            Ok(remove_computer(brain.store, &id)?)
        })?;
        self.signal.copy_now();
        Ok(())
    }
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
