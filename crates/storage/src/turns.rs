//! One after the other: two threads of this program never create the same name at the same time.
//!
//! Good servers make sure of that themselves, also for two computers. But some don't, and at
//! least one program should never replace its own files.

use std::collections::HashSet;
use std::sync::{Condvar, Mutex, PoisonError};

#[derive(Default)]
pub(crate) struct Turns {
    busy: Mutex<HashSet<String>>,
    changed: Condvar,
}

/// The right to work on a name, until it is dropped.
pub(crate) struct Turn<'a> {
    turns: &'a Turns,
    name: String,
}

impl Turns {
    /// Wait until no other thread works on this name.
    pub(crate) fn wait(&self, name: &str) -> Turn<'_> {
        let busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let mut busy = self
            .changed
            .wait_while(busy, |busy| busy.contains(name))
            .unwrap_or_else(PoisonError::into_inner);
        busy.insert(name.to_string());
        Turn {
            turns: self,
            name: name.to_string(),
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut busy = self
            .turns
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        busy.remove(&self.name);
        self.turns.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn only_one_thread_per_name() {
        let turns = Turns::default();
        let inside = [AtomicUsize::new(0), AtomicUsize::new(0)];
        thread::scope(|scope| {
            for n in 0..16 {
                let (turns, inside) = (&turns, &inside[n % 2]);
                scope.spawn(move || {
                    let _turn = turns.wait(if n % 2 == 0 { "a" } else { "b" });
                    assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                    thread::sleep(Duration::from_millis(5));
                    inside.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        // Another name does not have to wait.
        let _a = turns.wait("a");
        let _b = turns.wait("b");
    }
}
