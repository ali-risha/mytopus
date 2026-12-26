//! Opening the brain, and keeping it open between two requests.

use std::path::{Path, PathBuf};

use mytopus_core::files;
use mytopus_core::keychain;
use mytopus_core::setup::{self, Opened, SetupError};
use mytopus_core::store::{Store, StoreError};

use crate::config::Config;
use crate::error::{Answer, ApiError, Code};

/// Why the brain can't be used at the moment.
pub(crate) enum Closed {
    /// Nothing is set up yet.
    New,
    /// The keys can't be read from the keychain.
    Locked(ApiError),
    /// A newer Mytopus wrote it.
    Newer(ApiError),
    /// Its files on this computer are damaged. Trying again does not help.
    Damaged(ApiError),
    Broken(ApiError),
}

impl From<Closed> for ApiError {
    fn from(closed: Closed) -> Self {
        match closed {
            Closed::New => StoreError::Missing.into(),
            Closed::Locked(e) | Closed::Newer(e) | Closed::Damaged(e) | Closed::Broken(e) => e,
        }
    }
}

impl From<ApiError> for Closed {
    fn from(error: ApiError) -> Self {
        match error.code {
            Code::Newer => Self::Newer(error),
            Code::NotReady => Self::New,
            _ => Self::Broken(error),
        }
    }
}

impl From<StoreError> for Closed {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Damaged(_) | StoreError::WrongKey => Self::Damaged(error.into()),
            other => ApiError::from(other).into(),
        }
    }
}

impl From<SetupError> for Closed {
    fn from(error: SetupError) -> Self {
        match error {
            SetupError::Store(e) => e.into(),
            SetupError::Keychain(_) | SetupError::KeyMissing => Self::Locked(error.into()),
            other => ApiError::from(other).into(),
        }
    }
}

struct Slot {
    opened: Opened,
    /// Content of `device.json`. It changes when this computer is set up again.
    device: Vec<u8>,
    strict: bool,
}

/// One open brain. The work in the background has its own, so that nobody waits for the network.
pub(crate) struct Access {
    home: PathBuf,
    slot: Option<Slot>,
}

impl Access {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            slot: None,
        }
    }

    pub fn close(&mut self) {
        self.slot = None;
    }

    /// The brain with everything that other programs have added until now.
    pub fn open(&mut self) -> Result<(&mut Opened, Config), Closed> {
        if !Store::exists(&self.home) {
            self.slot = None;
            return Err(Closed::New);
        }
        let config = Config::load(&self.home)?;
        let path = self.home.join("device.json");
        let device = files::read(&path, 4096)
            .map_err(|e| ApiError::file(&path, &e))?
            .unwrap_or_default();
        self.slot = match self.slot.take().filter(|slot| slot.device == device) {
            Some(mut slot) => {
                let Opened { store, ring } = &mut slot.opened;
                store.refresh()?;
                ring.refresh(store.key())
                    .map_err(|e| ApiError::file(&self.home, &e))?;
                Some(slot)
            }
            None => {
                let keychain = keychain::open(&self.home).map_err(SetupError::from)?;
                Some(Slot {
                    opened: setup::open(&self.home, &*keychain)?,
                    device,
                    strict: false,
                })
            }
        };
        let slot = self.slot.as_mut().expect("it was opened above");
        if slot.strict != config.approve_on_each_computer {
            slot.strict = config.approve_on_each_computer;
            slot.opened.store.set_strict(slot.strict);
        }
        Ok((&mut slot.opened, config))
    }
}

/// If this computer does not belong to the brain any more, then the phase that the screens show,
/// and what the person has to know.
pub(crate) fn shut_out(store: &Store) -> Option<(&'static str, ApiError)> {
    let membership = &store.state().membership;
    if membership.belongs(store.me()) {
        None
    } else if membership.is_contested(store.me()) {
        let message = "This computer is shut out until you decide.";
        let hint = "It was removed by a computer that was removed itself, and Mytopus can't tell \
                    which of them is still yours. Open Mytopus on another one of your computers, \
                    and remove the wrong one there. If you have no other one, use your recovery \
                    kit. If you have decided already, and not for this computer, it stays shut \
                    out until you add it again.";
        let error = ApiError::new(Code::NotAllowed, message).hint(hint);
        Some(("contested", error))
    } else {
        Some(("removed", StoreError::Removed.into()))
    }
}

pub(crate) fn check_member(store: &Store) -> Answer<()> {
    shut_out(store).map_or(Ok(()), |(_, error)| Err(error))
}
