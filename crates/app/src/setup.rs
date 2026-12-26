//! The first start: a new brain, or getting the one from another computer.

use std::fs;
use std::io;
use std::process::Command;

use mytopus_agents::Os;
use mytopus_core::files;
use mytopus_core::keychain::{self, KeychainKind};
use mytopus_core::keys::PairCode;
use mytopus_core::pairing::{Joining, Step};
use mytopus_core::remote::Remote;
use mytopus_core::setup::{self, SetupError};
use mytopus_core::store::{Store, StoreError, now_ms};
use mytopus_storage::Place;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::brain::is_member;
use crate::config::{Config, Status};
use crate::error::{Answer, ApiError, Code};
use crate::kit::{Kit, NewKit, NewKitAnswer, read_key};
use crate::place::{self, Shown, Suggestion, suggestions};
use crate::{Inner, hold};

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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoverRequest {
    key: Zeroizing<String>,
    place: Shown,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    computer_name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JoinRequest {
    code: String,
    place: Shown,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    computer_name: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct JoinState {
    state: &'static str,
}

/// This computer waits for another one to let it in.
pub(crate) struct Join {
    joining: Joining,
    place: Place,
    secret: Option<Zeroizing<String>>,
    remote: Box<dyn Remote>,
    /// How it ended, if it did.
    end: Option<&'static str>,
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

    /// Make room for a brain. If this computer was removed from its old one, what is left of it
    /// is put aside. In any other case an existing brain is never touched.
    fn prepare(&self) -> Answer<()> {
        let home = &self.places.home;
        if !Store::exists(home) {
            return Ok(());
        }
        let mut access = hold(&self.brain);
        let (opened, _) = access.open()?;
        if is_member(&opened.store) {
            return Err(StoreError::Exists.into());
        }
        access.close();
        let aside = home.join(format!("removed-{}", now_ms()));
        let failed = |e: io::Error| {
            ApiError::file(home, &e).hint(
                "Close the AI agents that are running, because they may still use the old brain. \
                 Then try again.",
            )
        };
        files::private_dir(&aside).map_err(failed)?;
        for name in ["vault", "device.json", "checkout.json"] {
            match fs::rename(home.join(name), aside.join(name)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(failed(e)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Start with the settings of a new brain. How the app looks stays as it is.
    fn begin(
        &self,
        copy: Option<(Place, Option<Zeroizing<String>>)>,
        kit_saved: bool,
    ) -> Answer<()> {
        let home = &self.places.home;
        hold(&self.brain).close();
        let (place, name) = match copy {
            Some((place, secret)) => (Some(place), self.keep_secret(secret)?),
            None => (None, None),
        };
        Config::change(home, |config| {
            *config = Config {
                place,
                place_secret: name,
                kit_saved,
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
        self.prepare()?;
        let home = &self.places.home;
        let keychain = keychain::open(home)?;
        let (opened, key) = setup::create(home, &*keychain, &request.computer_name)?;
        drop(opened);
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
        let remote = open_existing(&place, request.secret.clone(), home)?;
        self.prepare()?;
        let keychain = keychain::open(home)?;
        let opened = setup::recover(home, &*keychain, &*remote, &key, &request.computer_name)?;
        drop(opened);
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
        let remote = open_existing(&place, request.secret.clone(), home)?;
        self.prepare()?;
        *hold(&self.joining) = Some(Join {
            joining: Joining::new(code, &request.computer_name),
            place,
            secret: request.secret,
            remote,
            end: None,
        });
        Ok(())
    }

    /// Each question of the screens also does the next step. That can take a while, so others
    /// that ask in the meantime get an answer at once.
    pub(crate) fn setup_join_status(&self) -> Answer<JoinState> {
        let Ok(mut slot) = self.joining.try_lock() else {
            return Ok(JoinState { state: "waiting" });
        };
        let Some(join) = &mut *slot else {
            return Err(
                ApiError::new(Code::NotReady, "This computer is not joining a brain.")
                    .hint("Enter the code from your other computer again."),
            );
        };
        if let Some(state) = join.end {
            return Ok(JoinState { state });
        }
        let home = &self.places.home;
        let keychain = keychain::open(home)?;
        let state = match join.joining.step(home, &*keychain, &*join.remote)? {
            Step::Waiting => return Ok(JoinState { state: "waiting" }),
            Step::Done(opened) => {
                drop(opened);
                self.begin(Some((join.place.clone(), join.secret.take())), true)?;
                "ready"
            }
            Step::Refused => "refused",
            Step::Expired => "expired",
        };
        join.end = Some(state);
        Ok(JoinState { state })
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
