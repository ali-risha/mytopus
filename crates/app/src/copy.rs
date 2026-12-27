//! Choosing where the encrypted copy is kept, and bringing it up to date.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::thread;
use std::time::Duration;

use mytopus_core::chats::Chats;
use mytopus_core::ids::{DeviceId, hex, random_bytes};
use mytopus_core::keychain;
use mytopus_core::remote::Remote;
use mytopus_core::store::now_ms;
use mytopus_core::sync::{self, Place as Found, SyncError, look};
use mytopus_storage::{HostKey, Place};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::config::{Config, Late, Status};
use crate::error::{Answer, ApiError, Code};
use crate::place::{self, Shown, Suggestion, same_login, suggestions};
use crate::{Brain, Inner, hold};

#[derive(Debug, Serialize)]
pub(crate) struct Copy {
    place: Option<Shown>,
    suggestions: Vec<Suggestion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckRequest {
    place: Shown,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
    /// The fingerprint of an SSH server that the person has just confirmed.
    #[serde(default)]
    trust: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Checked {
    ok: bool,
    has_brain: bool,
    same_brain: bool,
    /// How an SSH server proves who it is, if the person has to confirm that first.
    server_keys: Vec<ServerKey>,
    problem: Option<ApiError>,
}

#[derive(Debug, Serialize)]
struct ServerKey {
    kind: &'static str,
    fingerprint: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetRequest {
    place: Option<Shown>,
    #[serde(default)]
    secret: Option<Zeroizing<String>>,
}

/// What became of a change to who can open the brain.
#[derive(Debug, Serialize)]
pub(crate) struct Told {
    /// It is in the copy, so the other computers hear of it. With `false`, the copy could not be
    /// reached any more, or this computer can't read everything in it. Then nobody knows whether it
    /// counts for the others. Mytopus goes on trying.
    pub told: bool,
}

/// Whether this computer knows the key of an SSH server.
enum Known {
    Yes,
    New(Vec<ServerKey>),
    Changed(Vec<ServerKey>),
}

/// Make the folder of a place, if there is none yet. Returns whether that was needed.
fn make_folder(place: &Place) -> Answer<bool> {
    let Place::Folder { path } = place else {
        return Ok(false);
    };
    match fs::create_dir(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(ApiError::file(path, &e)),
    }
}

impl Inner {
    /// Put a password into the keychain. Returns the name it has there.
    pub(crate) fn keep_secret(&self, secret: Option<Zeroizing<String>>) -> Answer<Option<String>> {
        let Some(secret) = secret.filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let name = format!("copy-password-{}", hex(&random_bytes::<8>()));
        keychain::open(&self.places.home)?.set(&name, &secret)?;
        Ok(Some(name))
    }

    /// The password for a place: the one that was typed, or the saved one of the same server.
    fn secret_for(
        &self,
        place: &Place,
        typed: Option<Zeroizing<String>>,
        config: &Config,
    ) -> Answer<Option<Zeroizing<String>>> {
        if let Some(typed) = typed.filter(|s| !s.is_empty()) {
            return Ok(Some(typed));
        }
        let is_same = config.place.as_ref().is_some_and(|p| same_login(p, place));
        self.saved_secret(config.place_secret.as_ref().filter(|_| is_same))
    }

    fn saved_secret(&self, name: Option<&String>) -> Answer<Option<Zeroizing<String>>> {
        let Some(name) = name else {
            return Ok(None);
        };
        Ok(keychain::open(&self.places.home)?.get(name)?)
    }

    /// Open the place that the person chose.
    pub(crate) fn remote(&self, config: &Config) -> Answer<Box<dyn Remote>> {
        let Some(place) = &config.place else {
            return Err(ApiError::new(
                Code::NoCopy,
                "There is no place for the encrypted copy yet.",
            )
            .hint("Choose one first. Your computers find each other there."));
        };
        let secret = self.saved_secret(config.place_secret.as_ref())?;
        place::open(place, secret, &self.places.home)
    }

    pub(crate) fn copy_get(&self) -> Answer<Copy> {
        let config = Config::load(&self.places.home)?;
        Ok(Copy {
            place: config.place.as_ref().map(Shown::from),
            suggestions: suggestions(&self.places.machine),
        })
    }

    /// Whether there is a brain in a place, and whether it is this one.
    fn whose(&self, remote: &dyn Remote) -> Answer<Found> {
        if self.check_ready().is_err() {
            return Ok(look(remote, None)?);
        }
        self.own_brain(|brain| Ok(look(remote, Some((brain.store, brain.ring)))?))
    }

    pub(crate) fn copy_check(&self, request: CheckRequest) -> Answer<Checked> {
        let mut result = Checked {
            ok: false,
            has_brain: false,
            same_brain: false,
            server_keys: Vec::new(),
            problem: None,
        };
        result.problem = self.check_place(request, &mut result).err();
        result.ok = result.problem.is_none() && result.server_keys.is_empty();
        Ok(result)
    }

    /// Without the right key, somebody in between could pretend to be the server. They could not
    /// read the brain, but they could hold back changes. So the person confirms the key once.
    fn knows_server(&self, host: &str, port: u16, confirmed: Option<&str>) -> Answer<Known> {
        let folder = place::state_folder(&self.places.home);
        let keys = HostKey::fetch(host, port)?;
        let known = HostKey::trusted(&folder, host, port)?;
        if known.as_ref().is_some_and(|key| keys.contains(key)) {
            return Ok(Known::Yes);
        }
        let is_confirmed = |key: &&HostKey| confirmed == Some(key.fingerprint().as_str());
        if let Some(key) = keys.iter().find(is_confirmed) {
            key.trust(&folder)?;
            return Ok(Known::Yes);
        }
        let shown = keys.iter().map(|key| ServerKey {
            kind: key.kind(),
            fingerprint: key.fingerprint(),
        });
        let shown = shown.collect();
        Ok(match known {
            None => Known::New(shown),
            Some(_) => Known::Changed(shown),
        })
    }

    fn check_place(&self, request: CheckRequest, result: &mut Checked) -> Answer<()> {
        let config = Config::load(&self.places.home)?;
        let place = place::settle(request.place, &self.places)?;
        if let Place::Sftp { host, port, .. } = &place {
            match self.knows_server(host, *port, request.trust.as_deref())? {
                Known::Yes => {}
                Known::New(keys) => {
                    result.server_keys = keys;
                    return Ok(());
                }
                Known::Changed(keys) => {
                    result.server_keys = keys;
                    let message = "This server shows another key than before.";
                    return Err(ApiError::new(Code::Changed, message).hint(
                        "Maybe it was set up anew. But somebody could also pretend to be your server. \
                         Go on only if its owner or provider names you the new key.",
                    ));
                }
            }
        }
        let secret = self.secret_for(&place, request.secret, &config)?;
        let is_new = make_folder(&place)?;
        let checked = (|| {
            let remote = place::open(&place, secret, &self.places.home)?;
            let found = self.whose(&*remote)?;
            result.has_brain = found != Found::Empty;
            result.same_brain = found == Found::Ours;
            if found == Found::Other && self.check_ready().is_ok() {
                return Err(SyncError::OtherBrain.into());
            }
            Ok(mytopus_storage::check(&*remote)?)
        })();
        if is_new && let Place::Folder { path } = &place {
            // The person has not decided yet. An empty folder would only confuse.
            let _ = fs::remove_dir(path);
        }
        checked
    }

    pub(crate) fn copy_set(&self, request: SetRequest) -> Answer<()> {
        self.check_ready()?;
        let home = &self.places.home;
        let config = Config::load(home)?;
        let new = match request.place {
            None => None,
            Some(shown) => {
                let place = place::settle(shown, &self.places)?;
                let secret = self.secret_for(&place, request.secret, &config)?;
                make_folder(&place)?;
                let remote = place::open(&place, secret.clone(), home)?;
                if self.whose(&*remote)? == Found::Other {
                    return Err(SyncError::OtherBrain.into());
                }
                Some((place, self.keep_secret(secret)?))
            }
        };
        let (place, name) = new.map_or((None, None), |(place, name)| (Some(place), name));
        Config::change(home, |config| {
            config.place = place;
            config.place_secret = name;
        })?;
        Status::change(home, |status| {
            status.copied = None;
            status.copy_problem = None;
            status.missing.clear();
            status.lost = Late::default();
            status.locked = Late::default();
            status.twice.clear();
            status.is_copied = false;
            status.refused = 0;
            status.alarms.clear();
        })?;
        if let Some(old) = config.place_secret {
            keychain::open(home)?.delete(&old)?;
        }
        self.signal.copy_now();
        Ok(())
    }

    /// A computer that is shut out can ask for it as well. So the person sees at once whether it was
    /// let in again.
    pub(crate) fn copy_now(&self) -> Answer<()> {
        let mut access = hold(&self.brain);
        if self.with_any(&mut access, |brain| Ok(brain.config.place.is_some()))? {
            self.signal.copy_now();
        }
        Ok(())
    }

    /// Hear of what was changed on other computers, and tell them what was changed here. If another
    /// program is doing that right now, it waits for that one, but not for long.
    pub(crate) fn catch_up(&self, brain: &mut Brain) -> Answer<()> {
        for _ in 0..20 {
            if brain.config.place.is_none() || self.bring_copy_up_to_date(brain, false)? {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(500));
        }
        let message = "Mytopus is still busy with the encrypted copy.";
        Err(ApiError::new(Code::Busy, message).hint("Try again in a minute."))
    }

    /// Do something that changes who can open the brain. This computer hears of everything that the
    /// others have done right before that, and tells them right after it. Otherwise two computers
    /// could decide without knowing of each other, and one of them would shut out whom the other
    /// one has just let in.
    pub(crate) fn change_members(
        &self,
        brain: &mut Brain,
        work: impl FnOnce(&mut Brain) -> Answer<()>,
    ) -> Answer<Told> {
        self.catch_up(brain).map_err(|problem| {
            let then = match (problem.code, &problem.hint) {
                (Code::Offline, _) | (_, None) => {
                    "Connect this computer to your storage and try again. If you don't have that \
                     storage any more, choose another place for the copy first."
                }
                (_, Some(hint)) => hint,
            };
            let hint = format!(
                "Nothing was changed, because your other computers would not hear of it. {then}"
            );
            ApiError::new(problem.code, problem.message).hint(hint)
        })?;
        work(brain)?;
        let is_told = self.catch_up(brain).and_then(|()| self.check_locked());
        Ok(Told {
            told: is_told.is_ok(),
        })
    }

    /// Fails if this computer could not read everything when it last looked. Perhaps it was removed,
    /// or the others have another recovery kit by now.
    pub(crate) fn check_locked(&self) -> Answer<()> {
        match Status::load(&self.places.home)?.locked.count {
            0 => Ok(()),
            _ => Err(ApiError::locked_out()),
        }
    }

    /// Bring this computer and the copy to the same state, with `chats` also the chats, which can
    /// take much longer. Returns `false` if another program is doing it at the moment.
    ///
    /// Also a computer that is shut out does this. It tells the others whom it had removed itself
    /// before that, and it hears if the person lets it in again.
    pub(crate) fn bring_copy_up_to_date(&self, brain: &mut Brain, chats: bool) -> Answer<bool> {
        let home = &self.places.home;
        let result = self.remote(&brain.config).and_then(|remote| {
            let report = sync::sync(brain.store, brain.ring, &*remote)?;
            brain.store.check_place()?;
            if !report.busy {
                // Some of this is only ever said once, so nothing else may fail before.
                let show = brain.show();
                let twice = report.forked.iter().map(|id| show.computer(id)).collect();
                Status::change(home, |status| {
                    status.is_copied |= report.forked.contains(brain.store.me());
                    status.found(twice, report.refused);
                })?;
            }
            if chats && !(report.busy || report.removed) {
                Chats::new(brain.store, brain.ring).sync(&*remote)?;
            }
            Ok(report)
        });
        // The status belongs to the brain that is here now.
        brain.store.check_place()?;
        let report = match result {
            Ok(report) => report,
            Err(error) => {
                Status::change(home, |status| {
                    status.copy_tried = now_ms();
                    status.copy_problem = Some(error.clone());
                })?;
                return Err(error);
            }
        };
        if report.busy {
            return Ok(false);
        }
        let show = brain.show();
        let names = |ids: &BTreeSet<DeviceId>| ids.iter().map(|id| show.computer(id)).collect();
        Status::change(home, |status| {
            status.copy_tried = now_ms();
            status.copy_problem = None;
            status.locked.found(report.locked, status.copy_tried);
            if !(report.no_key || status.locked.is_open()) {
                status.copied = Some(status.copy_tried);
            }
            status.missing = names(&report.missing);
            status
                .lost
                .found(report.missing_contents, status.copy_tried);
        })?;
        Ok(true)
    }
}
