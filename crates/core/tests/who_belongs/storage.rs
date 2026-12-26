//! A storage that has problems, and that remembers everything that was ever written to it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use mytopus_core::remote::{Remote, RemoteError, RemoteFile};
use mytopus_core::setup::Opened;
use mytopus_core::sync::{SyncError, sync};

use super::common::Memory;

/// A file that somebody has just written. Perhaps it is gone again already.
pub struct Written {
    pub name: String,
    pub data: Vec<u8>,
    /// Not the computer that is at work, but the other one, see [`Storage::expect`].
    pub by_guest: bool,
}

/// A computer that is going to exchange while another one is at work.
struct Guest {
    /// After so many more calls.
    waits: usize,
    opened: Opened,
}

#[derive(Default)]
pub struct Storage {
    /// It can fail from some call on.
    pub memory: Memory,
    /// Show this list instead of the real one.
    pub old_list: Mutex<Option<Vec<RemoteFile>>>,
    written: Mutex<Vec<Written>>,
    guest: Mutex<Option<Guest>>,
    guest_is_in: AtomicBool,
    /// What the guest's exchange came to.
    guest_result: Mutex<Option<Result<(), SyncError>>>,
}

impl Storage {
    /// Let another computer exchange completely, right before one of the next calls.
    pub fn expect(&self, opened: Opened, waits: usize) {
        *self.guest.lock().unwrap() = Some(Guest { waits, opened });
        *self.guest_result.lock().unwrap() = None;
    }

    pub fn remember(&self, name: &str, data: &[u8]) {
        self.written.lock().unwrap().push(Written {
            name: name.to_owned(),
            data: data.to_vec(),
            by_guest: self.guest_is_in.load(Ordering::SeqCst),
        });
    }

    /// What was written since the last time, by the guest or by the others.
    pub fn take_written(&self, by_guest: bool) -> Vec<Written> {
        let mut written = self.written.lock().unwrap();
        let all = std::mem::take(&mut *written).into_iter();
        let (wanted, others) = all.partition(|file| file.by_guest == by_guest);
        *written = others;
        wanted
    }

    /// Nothing if there were not that many calls.
    pub fn result_of_guest(&self) -> Option<Result<(), SyncError>> {
        self.guest.lock().unwrap().take();
        self.guest_result.lock().unwrap().take()
    }

    fn let_guest_in(&self) {
        let mut waiting = self.guest.lock().unwrap();
        let is_next = waiting.as_ref().is_some_and(|guest| guest.waits == 0);
        if let Some(guest) = waiting.as_mut().filter(|_| !is_next) {
            guest.waits -= 1;
        }
        let next = waiting.take_if(|_| is_next);
        drop(waiting);
        if let Some(Guest { mut opened, .. }) = next {
            self.guest_is_in.store(true, Ordering::SeqCst);
            let result = sync(&mut opened.store, &mut opened.ring, self);
            *self.guest_result.lock().unwrap() = Some(result.map(|_| ()));
            self.guest_is_in.store(false, Ordering::SeqCst);
        }
    }
}

impl Remote for Storage {
    fn describe(&self) -> String {
        self.memory.describe()
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.let_guest_in();
        let new = self.memory.list(prefix)?;
        let old = self.old_list.lock().unwrap();
        let old = old.as_ref().map(|files| {
            let files = files.iter().filter(|file| file.name.starts_with(prefix));
            files.cloned().collect()
        });
        Ok(old.unwrap_or(new))
    }

    fn get(&self, name: &str, max: u64) -> Result<Vec<u8>, RemoteError> {
        self.let_guest_in();
        self.memory.get(name, max)
    }

    fn put_new(&self, name: &str, data: &[u8]) -> Result<(), RemoteError> {
        self.let_guest_in();
        self.memory.put_new(name, data)?;
        self.remember(name, data);
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), RemoteError> {
        self.let_guest_in();
        self.memory.delete(name)
    }
}
