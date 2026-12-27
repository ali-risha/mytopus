//! The first start: a new brain, or getting the one from another computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mytopus_agents::Os;
use mytopus_core::ids::{DeviceId, VaultId};
use mytopus_core::keychain::{self, Keychain, KeychainKind};
use mytopus_core::keys::PairCode;
use mytopus_core::pairing::{Joining, Step, Stop, VALID_MS};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{self, Answers, Opened, Recovery, SetupError};
use mytopus_core::store::{Lock, StoreError, lock, now_ms};
use mytopus_core::take_over::take_over;
use mytopus_core::{files, folder};
use mytopus_storage::Place;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::brain::{Closed, check_member};
use crate::computers::{Compared, Computer, check_number, computers_of, pass_on};
use crate::config::{Config, KnownKeys, Status};
use crate::error::{Answer, ApiError, Code};
use crate::kit::{Kit, NewKit, NewKitAnswer, read_key};
use crate::place::{self, Shown, Suggestion, suggestions};
use crate::{Inner, hold};

/// How long to wait for another program that sets up a brain.
const SETUP_WAIT: Duration = Duration::from_secs(5);
/// What makes a brain on this computer.
const PARTS: [&str; 2] = ["vault", "device.json"];
/// The notes about the readable folder. They stay when a new brain moves in. If it is the same
/// brain, they say which files belong to something that was deleted in the meantime. Those of
/// another brain are ignored.
const NOTES: &str = "checkout.json";

#[derive(Debug, Serialize)]
pub(crate) struct Look {
    computer_name: String,
    brain_folder: String,
    keychain: &'static str,
    agents: Vec<ShownAgent>,
    places: Vec<Suggestion>,
}

#[derive(Debug, Serialize)]
struct ShownAgent {
    id: &'static str,
    name: &'static str,
    installed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateRequest {
    computer_name: String,
    /// The brain that is here can't be opened, and the person wants to go on without it.
    #[serde(default)]
    put_aside: bool,
    /// The person wants a new brain that knows everything that this computer knows now, because the
    /// old one can't be made safe again.
    #[serde(default)]
    take_over: bool,
    /// Nothing comes along that these computers did from the given time on, by their own clocks, and
    /// nothing from the computers that they added since then.
    #[serde(default)]
    without: BTreeMap<String, i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpenRequest {
    key: Zeroizing<String>,
    place: Shown,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    #[serde(default)]
    put_aside: bool,
}

/// What the kit has opened.
#[derive(Debug, Serialize)]
pub(crate) struct Recoverable {
    /// Those that belong to the brain, and those that are contested.
    computers: Vec<Computer>,
    /// Others that somebody has removed, and that can be in again if the person says so.
    removed: Vec<Computer>,
    /// Names of computers whose changes have not arrived completely.
    missing: Vec<String>,
    /// There are files that can't be read yet. Nobody knows what is in them.
    incomplete: bool,
}

/// A question about answers that the person has not sent yet.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoverLookRequest {
    remove: Vec<String>,
    #[serde(default)]
    back: Vec<String>,
}

/// What would follow from the answers.
#[derive(Debug, Serialize)]
pub(crate) struct Loss {
    /// So many changes would not count any more. Nothing if nobody can say that.
    changes: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoverRequest {
    computer_name: String,
    /// The computers that the person does not have any more.
    remove: Vec<String>,
    /// Removed computers that still belong to the person.
    #[serde(default)]
    back: Vec<String>,
}

/// Where a new brain is made. What is there now stays as it is until the new one is complete, and
/// nobody else can set up a brain in the meantime.
struct Room {
    path: PathBuf,
    home: PathBuf,
    _lock: Lock,
}

impl Room {
    fn clear(&self) -> io::Result<()> {
        if self.path.join("device.json").exists()
            && let Ok(keychain) = keychain::open(&self.home)
        {
            setup::clean_up(&self.path, &*keychain);
        }
        match fs::remove_dir_all(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

impl Drop for Room {
    /// Nothing of a try that was given up stays here. After a success the brain has moved out.
    fn drop(&mut self) {
        let _ = self.clear();
    }
}

/// The recovery kit has opened the brain, and the person says which computers are lost.
pub(crate) struct Recovering {
    recovery: Recovery,
    remote: Box<dyn Remote>,
    place: Place,
    secret: Option<Zeroizing<String>>,
    /// All computers that the brain knew when the person looked, and those that were contested.
    seen: BTreeSet<DeviceId>,
    contested: BTreeSet<DeviceId>,
    put_aside: bool,
    room: Room,
}

impl Recovering {
    /// The answers of the person, if they are about computers that they have seen.
    fn answers(&self, computer: String, gone: &[String], back: &[String]) -> Answer<Answers> {
        let among = |ids: &[String], shown: &BTreeSet<DeviceId>| {
            let ids: Option<BTreeSet<DeviceId>> =
                ids.iter().map(|id| DeviceId::parse(id)).collect();
            let ids = ids.filter(|ids| ids.is_subset(shown));
            ids.ok_or_else(ApiError::not_found)
        };
        let gone = among(gone, self.recovery.computers())?;
        let mut back = among(back, self.recovery.removed())?;
        // The person was asked about these as well, and still has them.
        back.extend(self.contested.difference(&gone).cloned());
        Ok(Answers {
            computer,
            gone,
            back,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JoinRequest {
    code: String,
    place: Shown,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    computer_name: String,
    #[serde(default)]
    put_aside: bool,
}

/// How it goes with joining a brain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum JoinHow {
    /// The other computer has to do something.
    Waiting,
    /// The person has to compare the numbers.
    Asking,
    /// The brain is here.
    Ready,
    Refused,
    Expired,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct JoinState {
    state: JoinHow,
    /// The number that the other computer has to show as well.
    check: Option<String>,
}

/// This computer waits for another one to let it in. Whoever holds this may wait for the storage.
pub(crate) struct Join {
    joining: Joining,
    put_aside: bool,
    /// What it gets besides the brain.
    begin: Begin,
    /// The brain that has arrived, until it has its place.
    arrived: Option<Room>,
    talk: Arc<JoinTalk>,
}

/// The part of it that a no needs at once, even while a step is still busy with the storage.
pub(crate) struct JoinTalk {
    remote: Box<dyn Remote>,
    stop: Stop,
    until: i64,
    /// Only ever held for a moment.
    now: Mutex<JoinNow>,
}

struct JoinNow {
    state: JoinState,
    /// It is too late for a no, unless this fails.
    is_moving_in: bool,
}

impl JoinNow {
    fn is_open(&self) -> bool {
        matches!(self.state.state, JoinHow::Waiting | JoinHow::Asking)
    }

    fn set(&mut self, state: JoinHow, check: Option<String>) {
        self.state = JoinState { state, check };
    }
}

impl JoinTalk {
    fn state(&self) -> JoinState {
        hold(&self.now).state.clone()
    }

    fn is_open(&self) -> bool {
        hold(&self.now).is_open()
    }

    /// If the person has said no in the meantime, that stays.
    fn set(&self, state: JoinHow, check: Option<String>) {
        let mut now = hold(&self.now);
        if now.is_open() {
            now.set(state, check);
        }
    }

    /// The brain is about to get its place. Says whether the person still wants that.
    fn begin_to_move(&self) -> bool {
        let mut now = hold(&self.now);
        now.is_moving_in = now.is_open();
        now.is_moving_in
    }
}

/// What this computer gets together with a new brain.
struct Begin {
    place: Option<Place>,
    secret: Option<Zeroizing<String>>,
    kit_saved: bool,
    /// Everybody else gives a notice.
    known_keys: Option<KnownKeys>,
    /// The new brain has everything from the old one. So the settings still fit.
    goes_on: bool,
    /// The new brain, if only that one counts from now on. Without it, everything in the readable
    /// folder comes in.
    replaces: Option<VaultId>,
}

/// What was done until now of a move that has not come to its end.
#[derive(Default)]
struct Undo {
    /// From where to where.
    moved: Vec<(PathBuf, PathBuf)>,
    /// The name of a new password in the keychain.
    secret: Option<String>,
    config: Option<Config>,
    status: Option<Status>,
}

impl Undo {
    fn rename(&mut self, from: PathBuf, to: PathBuf, home: &Path) -> Answer<()> {
        if from.exists() {
            rename_soon(&from, &to).map_err(|e| in_use(home, &e))?;
            self.moved.push((from, to));
        }
        Ok(())
    }

    /// Everything is as it was before.
    fn run(self, home: &Path) {
        if let Some(old) = self.config {
            let _ = Config::change(home, |config| *config = old);
        }
        if let Some(old) = self.status {
            let _ = Status::change(home, |status| *status = old);
        }
        if let (Some(name), Ok(keychain)) = (self.secret, keychain::open(home)) {
            let _ = keychain.delete(&name);
        }
        for (from, to) in self.moved.iter().rev() {
            let _ = rename_soon(to, from);
        }
    }
}

/// Another program does not let go of a file of the old brain.
fn in_use(home: &Path, error: &io::Error) -> ApiError {
    ApiError::file(home, error).hint(
        "Close the AI agents that are running, because they may still use the old brain. Then try \
         again.",
    )
}

/// The name of this computer in its system settings.
fn computer_name(os: Os) -> String {
    let name = match os {
        Os::Windows => std::env::var("COMPUTERNAME").ok(),
        Os::Linux => fs::read_to_string("/proc/sys/kernel/hostname").ok(),
        Os::Mac => Command::new("/usr/sbin/scutil")
            .args(["--get", "ComputerName"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok()),
    };
    setup::clean_computer_name(name.as_deref().unwrap_or_default())
}

fn needs_name(name: &str) -> Answer<()> {
    if name.trim().is_empty() {
        return Err(ApiError::invalid("The computer needs a name.")
            .hint("Type a name, for example Laptop."));
    }
    Ok(())
}

impl Inner {
    pub(crate) fn setup_look(&self) -> Answer<Look> {
        let machine = &self.places.machine;
        let kind = keychain::open(&self.places.home)?.kind();
        let agents = self.known.connectors.iter().map(|c| ShownAgent {
            id: c.id(),
            name: c.name(),
            installed: c.detect(machine).installed,
        });
        Ok(Look {
            computer_name: computer_name(machine.os),
            brain_folder: self.places.brain.display().to_string(),
            keychain: match kind {
                KeychainKind::System => "system",
                KeychainKind::File => "file",
            },
            agents: agents.collect(),
            places: suggestions(machine),
        })
    }

    /// Whether this computer may go over to the brain of another computer. The person has to agree to
    /// that on both of them. So this may also put a brain aside that works.
    fn may_join(&self, put_aside: bool) -> Answer<()> {
        match self.may_set_up(put_aside) {
            Err(e) if e.code == Code::Exists && put_aside => Ok(()),
            other => other,
        }
    }

    /// Whether a brain may be set up here. If this computer was removed from its old one, or most
    /// likely was and can't read that, or if there is a copy of it somewhere, or if the old one can't
    /// be opened and the person wants to go on without it, then it may. In any other case an existing
    /// brain is never touched.
    fn may_set_up(&self, put_aside: bool) -> Answer<()> {
        match hold(&self.brain).open() {
            Ok((opened, _)) if check_member(&opened.store).is_ok() => {
                match Status::load(&self.places.home)?.may_set_up_again() {
                    true => Ok(()),
                    false => Err(StoreError::Exists.into()),
                }
            }
            Ok(_) | Err(Closed::New) => Ok(()),
            Err(Closed::Locked(_) | Closed::Damaged(_)) if put_aside => Ok(()),
            Err(closed) => Err(closed.into()),
        }
    }

    /// Only one program at a time may set up a brain.
    fn hold_setup(&self, wait: Duration) -> Answer<Lock> {
        Ok(lock(&self.places.home.join("setup.lock"), wait)?)
    }

    /// A room for a new brain, if one may be set up here.
    fn room(&self, wait: Duration, put_aside: bool) -> Answer<Room> {
        let lock = self.hold_setup(wait)?;
        self.may_set_up(put_aside)?;
        self.empty_room(lock)
    }

    fn empty_room(&self, lock: Lock) -> Answer<Room> {
        let room = self.room_as_it_is(lock);
        let made = room.clear().and_then(|()| files::private_dir(&room.path));
        made.map_err(|e| ApiError::file(&room.path, &e))?;
        Ok(room)
    }

    fn room_as_it_is(&self, lock: Lock) -> Room {
        Room {
            path: self.places.home.join("setting-up"),
            home: self.places.home.clone(),
            _lock: lock,
        }
    }

    /// Remove what is left of a set-up that never came to its end, for example because of a power
    /// cut.
    pub(crate) fn clear_room(&self) {
        if self.places.home.join("setting-up").exists()
            && let Ok(lock) = self.hold_setup(Duration::ZERO)
        {
            drop(self.room_as_it_is(lock));
        }
    }

    /// The new brain gets its place and its settings, and the old one is put aside. If any part of
    /// this does not work, everything is as it was, and the new brain is still in its room.
    ///
    /// `may_go` is asked right before the last step. Returns whether the brain has moved in.
    fn move_in(&self, room: &Room, begin: &Begin, may_go: impl FnOnce() -> bool) -> Answer<bool> {
        let home = &self.places.home;
        let mut access = hold(&self.brain);
        // What is in a brain that can't be read is maybe only left in the readable folder.
        let is_kept = begin.goes_on || access.open().is_ok();
        access.close();
        let _folder = match &begin.replaces {
            Some(vault) if is_kept => Some(folder::hand_over(home, vault)?),
            _ => None,
        };
        let aside = home.join(format!("old-{}", now_ms()));
        let mut undo = Undo::default();
        let result = self.try_to_move_in(&room.path, begin, &aside, may_go, &mut undo);
        if !matches!(result, Ok(true)) {
            undo.run(home);
            let _ = fs::remove_file(aside.join(NOTES));
            let _ = fs::remove_dir(&aside);
            return result;
        }
        // Nobody knows any more what this password is for.
        let old = undo.config.and_then(|config| config.place_secret);
        if let (Some(name), Ok(keychain)) = (old, keychain::open(home)) {
            let _ = keychain.delete(&name);
        }
        self.signal.changed();
        result
    }

    fn try_to_move_in(
        &self,
        room: &Path,
        begin: &Begin,
        aside: &Path,
        may_go: impl FnOnce() -> bool,
        undo: &mut Undo,
    ) -> Answer<bool> {
        let home = &self.places.home;
        if PARTS.iter().any(|name| home.join(name).exists()) {
            let notes = home.join(NOTES);
            let copy = || match notes.exists() {
                true => fs::copy(&notes, aside.join(NOTES)).map(|_| ()),
                false => Ok(()),
            };
            let made = files::private_dir(aside).and_then(|()| copy());
            made.map_err(|e| in_use(home, &e))?;
        }
        // The key and the changes of different brains are never there together, and only the
        // changes make the brain exist. So they come last.
        for name in PARTS {
            undo.rename(home.join(name), aside.join(name), home)?;
        }
        undo.rename(room.join("device.json"), home.join("device.json"), home)?;
        undo.secret = self.keep_secret(begin.secret.clone())?;
        let place_secret = undo.secret.clone();
        let old = Config::change(home, |config| {
            let old = config.clone();
            if !begin.goes_on {
                // How the app looks stays as it is.
                *config = Config {
                    theme: old.theme,
                    language: old.language.clone(),
                    ..Config::default()
                };
            }
            config.place = begin.place.clone();
            config.place_secret = place_secret;
            config.kit_saved = begin.kit_saved;
            config.known_keys = begin.known_keys.clone();
            old
        })?;
        undo.config = Some(old);
        undo.status = Some(Status::change(home, std::mem::take)?);
        if !may_go() {
            return Ok(false);
        }
        undo.rename(room.join("vault"), home.join("vault"), home)?;
        Ok(true)
    }

    /// There is only one way to set up this computer at a time. Whatever was begun before is given
    /// up.
    fn give_up_others(&self) {
        *hold(&self.recovering) = None;
        let talk = hold(&self.join_talk).clone();
        if let Some(talk) = talk {
            // If it is too late for that, the brain is here.
            let _ = self.stop_joining(&talk);
        }
        if let Ok(mut joining) = self.joining.try_lock() {
            *joining = None;
        }
    }

    pub(crate) fn setup_create(&self, request: CreateRequest) -> Answer<NewKitAnswer> {
        needs_name(&request.computer_name)?;
        self.give_up_others();
        let lock = self.hold_setup(SETUP_WAIT)?;
        if !request.take_over {
            self.may_set_up(request.put_aside)?;
        }
        let room = self.empty_room(lock)?;
        let keychain = keychain::open(&self.places.home)?;
        let (mut opened, key) = setup::create(&room.path, &*keychain, &request.computer_name)?;
        let old = match request.take_over {
            true => Some(self.fill(&mut opened, &*keychain, &request.without)?),
            false => None,
        };
        let begin = Begin {
            place: None,
            secret: None,
            kit_saved: false,
            known_keys: Some(known_in(&opened)),
            goes_on: request.take_over,
            replaces: request.take_over.then(|| opened.store.vault().clone()),
        };
        drop(opened);
        self.move_in(&room, &begin, || true)?;
        drop(old);
        let kit = Kit::of(&key, &setup::clean_computer_name(&request.computer_name));
        *hold(&self.kit) = Some(NewKit::first(key));
        Ok(NewKitAnswer { kit })
    }

    /// Bring everything that this computer knows into a new brain. Nobody can write into the old one
    /// as long as the result lives, because that would be lost.
    ///
    /// If this computer is shut out, then the new brain begins as if that had not happened. What the
    /// others who did it have done after that does not come along either.
    fn fill(
        &self,
        new: &mut Opened,
        keychain: &dyn Keychain,
        without: &BTreeMap<String, i64>,
    ) -> Answer<Lock> {
        let home = &self.places.home;
        let mut old = setup::open(home, keychain)?;
        let store = &mut old.store;
        let lock = store.hold()?;
        store.refresh()?;
        let config = Config::load(home)?;
        store.set_strict(config.approve_on_each_computer);

        let me = store.me().clone();
        let membership = &store.state().membership;
        let mut since: BTreeMap<DeviceId, Option<i64>> = BTreeMap::new();
        for reason in &membership.members[&me].out {
            since.insert(reason.by.by.clone(), None);
        }
        for (id, time) in without {
            let id = DeviceId::parse(id).filter(|id| membership.members.contains_key(id));
            let id = id.filter(|id| *id != me).ok_or_else(ApiError::not_found)?;
            since.insert(id, Some(time.saturating_sub(1)));
        }
        if !since.is_empty() {
            let end = |(id, until)| {
                let last = store.last_to_count(&id, until, &[&me]);
                (id, last)
            };
            let ends = since.into_iter().map(end).collect();
            store.read_as(&me, ends);
        }
        take_over(&old, new)?;
        Ok(lock)
    }

    /// Open the brain with the recovery kit, and tell which computers belong to it. Nothing
    /// changes in it yet.
    pub(crate) fn setup_recover_open(&self, request: OpenRequest) -> Answer<Recoverable> {
        let key = read_key(&request.key)?;
        let home = &self.places.home;
        let place = place::settle(request.place, &self.places)?;
        self.give_up_others();
        let mut slot = hold(&self.recovering);
        let room = self.room(SETUP_WAIT, request.put_aside)?;
        let remote = open_existing(&place, request.secret.clone(), home)?;
        let keychain = keychain::open(home)?;
        let recovery = Recovery::open(&room.path, &*keychain, &*remote, &key)?;

        let store = recovery.store().ok_or(SetupError::Changed)?;
        let membership = &store.state().membership;
        let members = &membership.members;
        let missing = recovery.missing().iter().filter_map(|id| members.get(id));
        let is_in = |ids: &BTreeSet<DeviceId>, one: &Computer| {
            DeviceId::parse(&one.id).is_some_and(|id| ids.contains(&id))
        };
        let all = computers_of(store).into_iter();
        let (computers, others): (Vec<_>, Vec<_>) =
            all.partition(|one| is_in(recovery.computers(), one));
        let removed = others.into_iter();
        let removed = removed.filter(|one| is_in(recovery.removed(), one));
        let answer = Recoverable {
            computers,
            removed: removed.collect(),
            missing: missing.map(|member| member.name.clone()).collect(),
            incomplete: recovery.is_incomplete(),
        };
        let contested = members.keys().filter(|id| membership.is_contested(id));
        *slot = Some(Recovering {
            seen: members.keys().cloned().collect(),
            contested: contested.cloned().collect(),
            recovery,
            remote,
            place,
            secret: request.secret,
            put_aside: request.put_aside,
            room,
        });
        Ok(answer)
    }

    /// What the person should know before they send these answers. Nothing changes.
    pub(crate) fn setup_recover_look(&self, request: RecoverLookRequest) -> Answer<Loss> {
        let slot = hold(&self.recovering);
        let open = slot.as_ref().ok_or_else(not_open)?;
        let answers = open.answers(String::new(), &request.remove, &request.back)?;
        Ok(Loss {
            changes: open.recovery.loss(&answers),
        })
    }

    /// The person has said which computers are lost. If this does not work, for example because
    /// the network fails, it can be asked for once more, also with other answers.
    pub(crate) fn setup_recover(&self, request: RecoverRequest) -> Answer<()> {
        needs_name(&request.computer_name)?;
        let mut slot = hold(&self.recovering);
        let open = slot.as_mut().ok_or_else(not_open)?;
        let answers = open.answers(request.computer_name, &request.remove, &request.back)?;
        // Maybe the brain that is here works again.
        self.may_set_up(open.put_aside)?;
        let keychain = keychain::open(&self.places.home)?;
        let result = open.recovery.finish(&*keychain, &*open.remote, &answers);
        let store = match result {
            Ok(store) => store,
            Err(error) => {
                if matches!(error, SetupError::Changed) {
                    // The person has to look at everything once more.
                    *slot = None;
                }
                return Err(error.into());
            }
        };
        let mut known = KnownKeys::all_of(&store.state().membership);
        // The person has not heard of the others.
        let is_known = |id: &DeviceId| id == store.me() || open.seen.contains(id);
        known.computers.retain(is_known);
        let begin = Begin {
            place: Some(open.place.clone()),
            secret: open.secret.clone(),
            kit_saved: true,
            known_keys: Some(known),
            goes_on: false,
            replaces: Some(store.vault().clone()),
        };
        self.move_in(&open.room, &begin, || true)?;
        *slot = None;
        Ok(())
    }

    pub(crate) fn setup_join_start(&self, request: JoinRequest) -> Answer<()> {
        needs_name(&request.computer_name)?;
        let code = PairCode::from_text(&request.code).ok_or_else(|| {
            ApiError::new(
                Code::Wrong,
                "This code is not complete or has a typing mistake.",
            )
            .hint("A code has 25 letters and digits. Compare it with the other computer.")
        })?;
        let home = &self.places.home;
        let place = place::settle(request.place, &self.places)?;
        self.give_up_others();
        self.may_join(request.put_aside)?;
        let remote = open_existing(&place, request.secret.clone(), home)?;
        let joining = Joining::new(code, &request.computer_name);
        let talk = Arc::new(JoinTalk {
            remote,
            stop: joining.stop(),
            until: now_ms() + VALID_MS,
            now: Mutex::new(JoinNow {
                state: JoinState {
                    state: JoinHow::Waiting,
                    check: None,
                },
                is_moving_in: false,
            }),
        });
        let mut slot = hold(&self.joining);
        *slot = Some(Join {
            joining,
            put_aside: request.put_aside,
            begin: Begin {
                place: Some(place),
                secret: request.secret,
                kit_saved: true,
                known_keys: None,
                goes_on: false,
                replaces: None,
            },
            arrived: None,
            talk: Arc::clone(&talk),
        });
        *hold(&self.join_talk) = Some(talk);
        Ok(())
    }

    /// Each question of the screens also does the next step. That can take a while, so others
    /// that ask in the meantime get an answer at once.
    pub(crate) fn setup_join_status(&self) -> Answer<JoinState> {
        let talk = hold(&self.join_talk).clone().ok_or_else(not_joining)?;
        if let Ok(mut slot) = self.joining.try_lock()
            && let Some(join) = slot.as_mut().filter(|j| Arc::ptr_eq(&j.talk, &talk))
        {
            self.join_step(join)?;
        }
        Ok(talk.state())
    }

    /// What the person says after they have compared the numbers of both computers.
    pub(crate) fn setup_join_answer(&self, answer: Compared) -> Answer<()> {
        let talk = hold(&self.join_talk).clone().ok_or_else(not_joining)?;
        if !answer.yes {
            return self.stop_joining(&talk);
        }
        let mut slot = hold(&self.joining);
        let join = slot.as_mut().filter(|j| Arc::ptr_eq(&j.talk, &talk));
        let join = join.filter(|_| talk.is_open()).ok_or_else(not_joining)?;
        check_number(answer.check.as_deref(), join.joining.number())?;
        join.joining.say_yes(&answer.check.unwrap_or_default());
        Ok(())
    }

    /// The person said no. After that, the brain does not get its place here, unless it has it
    /// already.
    pub(crate) fn stop_joining(&self, talk: &Arc<JoinTalk>) -> Answer<()> {
        let mut step = None;
        loop {
            let mut now = hold(&talk.now);
            if now.is_moving_in && step.is_none() {
                drop(now);
                // This comes to its end soon, and then it is clear. No other step begins before
                // that.
                step = Some(hold(&self.joining));
                continue;
            }
            if now.state.state == JoinHow::Ready {
                return Err(
                    ApiError::new(Code::Exists, "This computer was added already.").hint(
                        "If you don't want that, remove it in the list of computers on your other \
                         computer.",
                    ),
                );
            }
            if !now.is_open() {
                return Ok(());
            }
            now.set(JoinHow::Refused, None);
            break;
        }
        drop(step);
        // Here it is over in any case. If this never arrives, the person can still say no on the
        // other computer.
        let talk = Arc::clone(talk);
        pass_on(talk.until, move || talk.stop.tell(&*talk.remote).is_ok());
        Ok(())
    }

    fn join_step(&self, join: &mut Join) -> Answer<()> {
        let talk = Arc::clone(&join.talk);
        if talk.is_open() && join.arrived.is_none() {
            // Maybe a brain was set up in another way in the meantime.
            let room = self.hold_setup(Duration::ZERO).and_then(|lock| {
                self.may_join(join.put_aside)?;
                self.empty_room(lock)
            });
            let room = match room {
                Err(e) if e.code == Code::Busy => return Ok(()),
                other => other?,
            };
            let keychain = keychain::open(&self.places.home)?;
            let step = join.joining.step(&room.path, &*keychain, &*talk.remote)?;
            match step {
                Step::Waiting => talk.set(JoinHow::Waiting, join.joining.number()),
                Step::Compare => talk.set(JoinHow::Asking, join.joining.number()),
                Step::Refused => talk.set(JoinHow::Refused, None),
                Step::Expired => talk.set(JoinHow::Expired, None),
                Step::Done(opened) => {
                    join.begin.known_keys = Some(known_in(&opened));
                    join.begin.replaces = Some(opened.store.vault().clone());
                    join.arrived = Some(room);
                }
            }
        }
        if !talk.is_open() {
            // Nothing stays here of a brain that the person does not want.
            join.arrived = None;
        }
        let Some(room) = &join.arrived else {
            return Ok(());
        };
        let result = self.move_in(room, &join.begin, || talk.begin_to_move());
        let mut now = hold(&talk.now);
        now.is_moving_in = false;
        if result? {
            now.set(JoinHow::Ready, None);
        }
        drop(now);
        // Either it has its place, or nobody wants it.
        join.arrived = None;
        if talk.state().state == JoinHow::Ready {
            join.begin.secret = None;
            join.joining.clean_up(&*talk.remote);
        }
        Ok(())
    }
}

/// Everybody who can open this brain now, because the person knows about them.
fn known_in(opened: &Opened) -> KnownKeys {
    KnownKeys::all_of(&opened.store.state().membership)
}

fn not_open() -> ApiError {
    ApiError::new(Code::NotReady, "No brain was opened with a recovery kit.")
        .hint("Enter your recovery key again.")
}

fn not_joining() -> ApiError {
    ApiError::new(Code::NotReady, "This computer is not joining a brain.")
        .hint("Enter the code from your other computer again.")
}

/// Rename something that another program may be reading just now.
fn rename_soon(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

/// Open a place that should have a brain in it.
fn open_existing(
    place: &Place,
    secret: Option<Zeroizing<String>>,
    home: &std::path::Path,
) -> Answer<Box<dyn Remote>> {
    if let Place::Folder { path } = place
        && !path.is_dir()
    {
        return Err(SetupError::NoBrain.into());
    }
    let remote = place::open(place, secret, home)?;
    match mytopus_core::sync::look(&*remote, None)? {
        mytopus_core::sync::Place::Empty => Err(SetupError::NoBrain.into()),
        _ => Ok(remote),
    }
}
