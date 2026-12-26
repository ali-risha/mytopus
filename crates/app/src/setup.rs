//! The first start: a new brain, or getting the one from another computer.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use mytopus_agents::Os;
use mytopus_core::files;
use mytopus_core::keychain::{self, KeychainKind};
use mytopus_core::keys::PairCode;
use mytopus_core::pairing::{Joining, Step};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{self, SetupError};
use mytopus_core::store::{Lock, StoreError, lock, now_ms};
use mytopus_storage::Place;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::brain::{Closed, is_member};
use crate::computers::{Compared, check_number};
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
pub(crate) struct RecoverRequest {
    key: Zeroizing<String>,
    place: Shown,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    computer_name: String,
    #[serde(default)]
    put_aside: bool,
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

    /// A new brain is made in a folder of its own. What is there now stays as it is until the new
    /// one is complete.
    fn room(&self) -> Answer<PathBuf> {
        let room = self.places.home.join("setting-up");
        let failed = |e: io::Error| ApiError::file(&room, &e);
        match fs::remove_dir_all(&room) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(e)),
            _ => {}
        }
        files::private_dir(&room).map_err(failed)?;
        Ok(room)
    }

    /// The new brain takes the place of the old one, which is put aside.
    fn move_in(&self, room: &Path) -> Answer<()> {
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
        let _ = fs::remove_dir_all(room);
        result.map_err(|e: io::Error| {
            ApiError::file(home, &e).hint(
                "Close the AI agents that are running, because they may still use the old brain. \
                 Then try again.",
            )
        })
    }

    /// Start with the settings of a new brain. How the app looks stays as it is.
    fn begin(
        &self,
        copy: Option<(Place, Option<Zeroizing<String>>)>,
        kit_saved: bool,
    ) -> Answer<()> {
        let home = &self.places.home;
        // Whoever is there now is no news for the person.
        let mut access = hold(&self.brain);
        access.close();
        let now = access.open().ok();
        let known_keys = now.map(|(brain, _)| KnownKeys::all_of(&brain.store.state().membership));
        drop(access);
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
        let _lock = self.hold_setup(SETUP_WAIT)?;
        self.may_set_up(request.put_aside)?;
        let room = self.room()?;
        let keychain = keychain::open(&self.places.home)?;
        let (opened, key) = setup::create(&room, &*keychain, &request.computer_name)?;
        drop(opened);
        self.move_in(&room)?;
        self.begin(None, false)?;
        let kit = Kit::of(&key, &setup::clean_computer_name(&request.computer_name));
        *hold(&self.kit) = Some(NewKit::first(key));
        Ok(NewKitAnswer { kit })
    }

    pub(crate) fn setup_recover(&self, request: RecoverRequest) -> Answer<()> {
        needs_name(&request.computer_name)?;
        let key = read_key(&request.key)?;
        let home = &self.places.home;
        let place = place::settle(request.place, &self.places)?;
        let _lock = self.hold_setup(SETUP_WAIT)?;
        self.may_set_up(request.put_aside)?;
        let remote = open_existing(&place, request.secret.clone(), home)?;
        let room = self.room()?;
        let keychain = keychain::open(home)?;
        let opened = setup::recover(&room, &*keychain, &*remote, &key, &request.computer_name)?;
        drop(opened);
        self.move_in(&room)?;
        self.begin(Some((place, request.secret)), true)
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
        let _lock = match self.hold_setup(Duration::ZERO) {
            Err(e) if e.code == Code::Busy => return Ok(join.state("waiting")),
            other => other?,
        };
        // Maybe it was set up in another way in the meantime.
        self.may_set_up(join.put_aside)?;
        let room = self.room()?;
        let keychain = keychain::open(&self.places.home)?;
        let state = match join.joining.step(&room, &*keychain, &*join.remote)? {
            Step::Waiting => return Ok(join.state("waiting")),
            Step::Compare => return Ok(join.state("asking")),
            Step::Done(opened) => {
                drop(opened);
                self.move_in(&room)?;
                self.begin(Some((join.place.clone(), join.secret.take())), true)?;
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
