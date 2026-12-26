//! The first start: a new brain, or getting the one from another computer.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use mytopus_agents::Os;
use mytopus_core::files;
use mytopus_core::ids::DeviceId;
use mytopus_core::keychain::{self, KeychainKind};
use mytopus_core::keys::PairCode;
use mytopus_core::pairing::{Joining, Step};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{self, Recovery, SetupError};
use mytopus_core::store::{Lock, StoreError, lock, now_ms};
use mytopus_storage::Place;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::brain::{Closed, is_member};
use crate::computers::{Compared, Computer, check_number, computers_of};
use crate::config::{Config, KnownKeys, Status};
use crate::error::{Answer, ApiError, Code};
use crate::kit::{Kit, NewKit, NewKitAnswer, read_key};
use crate::place::{self, Shown, Suggestion, suggestions};
use crate::{Inner, hold};

/// How long to wait for another program that sets up a brain.
const SETUP_WAIT: Duration = Duration::from_secs(5);
/// The files that make a brain on this computer.
const PARTS: [&str; 3] = ["vault", "device.json", "checkout.json"];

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
    computers: Vec<Computer>,
    /// Names of computers whose changes have not arrived completely.
    missing: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoverRequest {
    computer_name: String,
    /// The computers that the person does not have any more.
    remove: Vec<String>,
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
    /// The computers that the person is asked about.
    asked: BTreeSet<DeviceId>,
    put_aside: bool,
    room: Room,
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

#[derive(Debug, Clone, Serialize)]
pub(crate) struct JoinState {
    state: &'static str,
    /// The number that the other computer has to show as well.
    check: Option<String>,
}

/// This computer waits for another one to let it in.
pub(crate) struct Join {
    joining: Joining,
    place: Place,
    secret: Option<Zeroizing<String>>,
    remote: Box<dyn Remote>,
    put_aside: bool,
    /// How it ended, if it did.
    end: Option<&'static str>,
}

impl Join {
    fn state(&self, state: &'static str) -> JoinState {
        let check = match self.end {
            None => self.joining.number(),
            Some(_) => None,
        };
        JoinState { state, check }
    }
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

    /// Whether a brain may be set up here. If this computer was removed from its old one, or if
    /// the old one can't be opened and the person wants to go on without it, then it may. In any
    /// other case an existing brain is never touched.
    fn may_set_up(&self, put_aside: bool) -> Answer<()> {
        match hold(&self.brain).open() {
            Ok((opened, _)) if is_member(&opened.store) => Err(StoreError::Exists.into()),
            Ok(_) | Err(Closed::New) => Ok(()),
            Err(Closed::Locked(_) | Closed::Damaged(_)) if put_aside => Ok(()),
            Err(closed) => Err(closed.into()),
        }
    }

    /// Only one program at a time may set up a brain.
    fn hold_setup(&self, wait: Duration) -> Answer<Lock> {
        Ok(lock(&self.places.home.join("setup.lock"), wait)?)
    }

    /// An empty room for a new brain, if one may be set up here.
    fn room(&self, wait: Duration, put_aside: bool) -> Answer<Room> {
        let lock = self.hold_setup(wait)?;
        self.may_set_up(put_aside)?;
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

    /// The new brain takes the place of the old one, which is put aside. If that does not work,
    /// both are where they were.
    fn move_in(&self, room: &Room) -> Answer<()> {
        let room = &room.path;
        let home = &self.places.home;
        let mut access = hold(&self.brain);
        access.close();
        let aside = home.join(format!("old-{}", now_ms()));
        let mut moved = Vec::new();
        let result = (|| {
            if PARTS.iter().any(|name| home.join(name).exists()) {
                files::private_dir(&aside)?;
            }
            // The key and the changes of different brains are never there together, and only the
            // changes make the brain exist.
            let old = PARTS.map(|name| (home.join(name), aside.join(name)));
            let new = ["device.json", "vault"].map(|name| (room.join(name), home.join(name)));
            for (from, to) in old.into_iter().chain(new) {
                if from.exists() {
                    rename_soon(&from, &to)?;
                    moved.push((from, to));
                }
            }
            Ok(())
        })();
        if result.is_err() {
            for (from, to) in moved.iter().rev() {
                let _ = fs::rename(to, from);
            }
            let _ = fs::remove_dir(&aside);
        }
        result.map_err(|e: io::Error| {
            ApiError::file(home, &e).hint(
                "Close the AI agents that are running, because they may still use the old brain. \
                 Then try again.",
            )
        })
    }

    /// Start with the settings of a new brain. How the app looks stays as it is. `news` are
    /// computers that the person has not heard of.
    fn begin(
        &self,
        copy: Option<(Place, Option<Zeroizing<String>>)>,
        kit_saved: bool,
        news: &BTreeSet<DeviceId>,
    ) -> Answer<()> {
        let home = &self.places.home;
        // Everybody else who is there now is known.
        let mut access = hold(&self.brain);
        access.close();
        let now = access.open().ok();
        let mut known_keys =
            now.map(|(brain, _)| KnownKeys::all_of(&brain.store.state().membership));
        drop(access);
        if let Some(known) = &mut known_keys {
            known.computers.retain(|id| !news.contains(id));
        }
        let (place, name) = match copy {
            Some((place, secret)) => (Some(place), self.keep_secret(secret)?),
            None => (None, None),
        };
        Config::change(home, |config| {
            *config = Config {
                place,
                place_secret: name,
                kit_saved,
                known_keys,
                theme: config.theme,
                language: config.language.clone(),
                ..Config::default()
            };
        })?;
        Status::change(home, |status| *status = Status::default())?;
        self.signal.changed();
        Ok(())
    }

    pub(crate) fn setup_create(&self, request: CreateRequest) -> Answer<NewKitAnswer> {
        needs_name(&request.computer_name)?;
        *hold(&self.recovering) = None;
        let room = self.room(SETUP_WAIT, request.put_aside)?;
        let keychain = keychain::open(&self.places.home)?;
        let (opened, key) = setup::create(&room.path, &*keychain, &request.computer_name)?;
        drop(opened);
        self.move_in(&room)?;
        self.begin(None, false, &BTreeSet::new())?;
        let kit = Kit::of(&key, &setup::clean_computer_name(&request.computer_name));
        *hold(&self.kit) = Some(NewKit::first(key));
        Ok(NewKitAnswer { kit })
    }

    /// Open the brain with the recovery kit, and tell which computers belong to it. Nothing
    /// changes in it yet.
    pub(crate) fn setup_recover_open(&self, request: OpenRequest) -> Answer<Recoverable> {
        let key = read_key(&request.key)?;
        let home = &self.places.home;
        let place = place::settle(request.place, &self.places)?;
        let mut slot = hold(&self.recovering);
        *slot = None;
        let room = self.room(SETUP_WAIT, request.put_aside)?;
        let remote = open_existing(&place, request.secret.clone(), home)?;
        let keychain = keychain::open(home)?;
        let recovery = Recovery::open(&room.path, &*keychain, &*remote, &key)?;

        let store = recovery.store();
        let members = &store.state().membership.members;
        let missing = recovery.missing().iter().filter_map(|id| members.get(id));
        let mut answer = Recoverable {
            computers: computers_of(store),
            missing: missing.map(|member| member.name.clone()).collect(),
        };
        answer.computers.retain(|computer| !computer.removed);
        *slot = Some(Recovering {
            asked: members.keys().cloned().collect(),
            recovery,
            remote,
            place,
            secret: request.secret,
            put_aside: request.put_aside,
            room,
        });
        Ok(answer)
    }

    /// The person has said which computers are lost. If this does not work, for example because
    /// the network fails, it can be asked for once more.
    pub(crate) fn setup_recover(&self, request: RecoverRequest) -> Answer<()> {
        needs_name(&request.computer_name)?;
        let mut slot = hold(&self.recovering);
        let open = slot.as_mut().ok_or_else(|| {
            ApiError::new(Code::NotReady, "No brain was opened with a recovery kit.")
                .hint("Enter your recovery key again.")
        })?;
        let ids = request.remove.iter().map(|id| DeviceId::parse(id));
        let gone: Option<BTreeSet<DeviceId>> = ids.collect();
        let gone = gone.filter(|gone| gone.is_subset(&open.asked));
        let gone = gone.ok_or_else(ApiError::not_found)?;
        // Maybe the brain that is here works again.
        self.may_set_up(open.put_aside)?;
        open.recovery
            .finish(&*open.remote, &request.computer_name, &gone)?;
        let store = open.recovery.store();
        let news = store.state().membership.members.keys();
        let news = news.filter(|id| *id != store.me() && !open.asked.contains(id));
        let news: BTreeSet<DeviceId> = news.cloned().collect();
        self.move_in(&open.room)?;
        let copy = (open.place.clone(), open.secret.take());
        *slot = None;
        self.begin(Some(copy), true, &news)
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
        *hold(&self.recovering) = None;
        self.may_set_up(request.put_aside)?;
        let remote = open_existing(&place, request.secret.clone(), home)?;
        let join = Join {
            joining: Joining::new(code, &request.computer_name),
            place,
            secret: request.secret,
            remote,
            put_aside: request.put_aside,
            end: None,
        };
        let mut slot = hold(&self.joining);
        *hold(&self.joining_seen) = Some(join.state("waiting"));
        *slot = Some(join);
        Ok(())
    }

    /// Each question of the screens also does the next step. That can take a while, so others
    /// that ask in the meantime get an answer at once.
    pub(crate) fn setup_join_status(&self) -> Answer<JoinState> {
        let Ok(mut slot) = self.joining.try_lock() else {
            return hold(&self.joining_seen).clone().ok_or_else(not_joining);
        };
        let join = slot.as_mut().ok_or_else(not_joining)?;
        let state = self.join_step(join)?;
        *hold(&self.joining_seen) = Some(state.clone());
        Ok(state)
    }

    /// What the person says after they have compared the numbers of both computers.
    pub(crate) fn setup_join_answer(&self, answer: Compared) -> Answer<()> {
        let mut slot = hold(&self.joining);
        let join = slot.as_mut().filter(|join| join.end.is_none());
        let join = join.ok_or_else(not_joining)?;
        if !answer.yes {
            join.end = Some("refused");
            // Here it is over in any case. If this does not arrive, the person can still say no on
            // the other computer.
            let _ = join.joining.stop(&*join.remote);
            return Ok(());
        }
        check_number(answer.check.as_deref(), join.joining.number())?;
        join.joining.say_yes(&answer.check.unwrap_or_default());
        Ok(())
    }

    fn join_step(&self, join: &mut Join) -> Answer<JoinState> {
        if let Some(state) = join.end {
            return Ok(join.state(state));
        }
        // Maybe a brain was set up in another way in the meantime.
        let room = match self.room(Duration::ZERO, join.put_aside) {
            Err(e) if e.code == Code::Busy => return Ok(join.state("waiting")),
            other => other?,
        };
        let keychain = keychain::open(&self.places.home)?;
        let state = match join.joining.step(&room.path, &*keychain, &*join.remote)? {
            Step::Waiting => return Ok(join.state("waiting")),
            Step::Compare => return Ok(join.state("asking")),
            Step::Done(opened) => {
                drop(opened);
                self.move_in(&room)?;
                let copy = (join.place.clone(), join.secret.take());
                self.begin(Some(copy), true, &BTreeSet::new())?;
                "ready"
            }
            Step::Refused => "refused",
            Step::Expired => "expired",
        };
        join.end = Some(state);
        Ok(join.state(state))
    }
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
