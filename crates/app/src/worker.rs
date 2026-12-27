//! The work in the background: brain folder, agents' files, encrypted copy and chats.
//!
//! Every Mytopus program that runs for a while could do it, the app as well as the programs that
//! agents start. One of them at a time does. Nothing breaks if two do it at the same time,
//! because each part has a lock of its own. It would only be a waste.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use mytopus_core::files;
use mytopus_core::folder;
use mytopus_core::ids::DeviceId;
use mytopus_core::store::{Lock, lock, now_ms};
use serde::{Deserialize, Serialize};

use crate::brain::Access;
use crate::config::{FileProblem, Status};
use crate::error::{Answer, ApiError};
use crate::{Brain, Inner, hold, sync};

/// How often to look for something to do.
const TICK: Duration = Duration::from_secs(2);
/// So many files with problems are named, the others are only counted.
const MAX_PROBLEMS: usize = 100;
const FOLDER_EVERY: Duration = Duration::from_secs(10);
const COPY_EVERY: Duration = Duration::from_secs(60);
const COPY_AT_MOST: Duration = Duration::from_secs(15 * 60);
/// After a problem with the Git history.
const HISTORY_PAUSE: Duration = Duration::from_secs(60);
const CHATS_EVERY: Duration = Duration::from_secs(120);
const SYNC_EVERY: Duration = Duration::from_secs(60);
/// Somebody may still be writing what was found, so look again before it counts.
const SYNC_AGAIN: Duration = Duration::from_secs(4);
/// Changes often come together, so wait a moment before passing them on.
const SETTLE: Duration = Duration::from_millis(1500);
/// If the program whose turn it is has not been seen for so long, somebody else goes on.
const SILENT: Duration = Duration::from_secs(180);
const SIGN_EVERY: Duration = Duration::from_secs(60);
/// The longest time in which a wish for a new copy counts as being worked on.
const WISH_MS: i64 = 60_000;

/// Tells the background work, also in other programs, that there is something to do.
#[derive(Default)]
pub(crate) struct Signal {
    wishes: Mutex<Wishes>,
    bell: Condvar,
}

#[derive(Debug, Clone, Copy, Default)]
struct Wishes {
    stop: bool,
    changed: bool,
    copy: bool,
    /// Somebody in this program is updating the copy right now.
    copying: bool,
    /// When the person last asked for a new copy.
    asked: i64,
}

impl Signal {
    fn tell(&self, change: impl FnOnce(&mut Wishes)) {
        change(&mut hold(&self.wishes));
        self.bell.notify_all();
    }

    pub fn changed(&self) {
        self.tell(|w| w.changed = true);
    }

    pub fn copy_now(&self) {
        self.tell(|w| {
            w.copy = true;
            w.asked = now_ms();
        });
    }

    pub fn stop(&self) {
        self.tell(|w| w.stop = true);
    }

    /// Whether the copy is being updated, as far as this program knows. `tried` is when any
    /// program last tried it.
    pub fn is_copying(&self, tried: i64) -> bool {
        let wishes = hold(&self.wishes);
        wishes.copying || (wishes.asked > tried && now_ms() - wishes.asked < WISH_MS)
    }

    /// Wait until there is something to do, or for the given time.
    fn wait(&self, time: Duration) -> Wishes {
        let mut wishes = hold(&self.wishes);
        if !(wishes.stop || wishes.changed || wishes.copy) {
            let result = self.bell.wait_timeout(wishes, time);
            wishes = result.unwrap_or_else(PoisonError::into_inner).0;
        }
        let taken = *wishes;
        wishes.changed = false;
        wishes.copy = false;
        taken
    }
}

struct Worker {
    app: Arc<Inner>,
    access: Access,
    turn: Option<Lock>,
    signed: Option<Instant>,
    /// Content of the file `wake`, with which other programs ask for an update.
    wake: Vec<u8>,
    heights: BTreeMap<DeviceId, u64>,
    /// The folder when nothing was left to do there.
    seen: folder::Last,
    /// The state that is in the Git history.
    recorded: BTreeMap<DeviceId, u64>,
    history_at: Instant,
    changed: Option<Instant>,
    folder_at: Instant,
    copy_at: Instant,
    chats_at: Instant,
    sync_at: Instant,
    /// What was new in the files of the agents the last time.
    found: sync::Found,
    failed: u32,
    /// Parts of the work in which Mytopus itself made a mistake: how often in a row, and when to
    /// try them again.
    broken: BTreeMap<Part, (u32, Instant)>,
}

/// The parts of the work in the background. A mistake in one of them does not end the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Part {
    Look,
    Folder,
    History,
    Agents,
    Copy,
    Chats,
    Sync,
}

impl Part {
    /// Fits after "Mytopus made a mistake while".
    pub fn doing(self) -> &'static str {
        match self {
            Self::Look => "looking for changes",
            Self::Folder => "keeping the brain folder up to date",
            Self::History => "writing the history",
            Self::Agents => "keeping your agents up to date",
            Self::Copy => "updating the encrypted copy",
            Self::Chats => "saving chats",
            Self::Sync => "looking for what is new in your agents",
        }
    }
}

/// Runs until [`Signal::stop`].
pub(crate) fn run(app: Arc<Inner>) {
    app.clear_room();
    let mut worker = Worker::new(app);
    loop {
        let wishes = worker.app.signal.wait(TICK);
        if wishes.stop {
            return;
        }
        worker.careful(Part::Look, |worker| worker.step(wishes));
    }
}

/// Do everything once, in this thread.
pub(crate) fn once(app: &Arc<Inner>) {
    app.watch_guests(true);
    let mut worker = Worker::new(app.clone());
    worker.folder();
    worker.history();
    // The first look only notes what is new, the second one brings it in.
    worker.sync();
    worker.sync();
    worker.agents();
    worker.chats();
    worker.copy();
    // What came from other computers goes to the folder and the agents.
    worker.folder();
    worker.history();
    worker.agents();
}

impl Worker {
    fn new(app: Arc<Inner>) -> Self {
        let now = Instant::now();
        Self {
            access: Access::new(&app.places.home),
            app,
            turn: None,
            signed: None,
            wake: Vec::new(),
            heights: BTreeMap::new(),
            seen: folder::Last::default(),
            recorded: BTreeMap::new(),
            history_at: now,
            changed: None,
            folder_at: now,
            copy_at: now,
            // The start of a program is busy enough.
            chats_at: now + Duration::from_secs(20),
            sync_at: now + Duration::from_secs(5),
            found: sync::Found::default(),
            failed: 0,
            broken: BTreeMap::new(),
        }
    }

    /// Do a part of the work. If Mytopus itself makes a mistake in it, the other parts go on, the
    /// person hears of it, and this part is tried again later.
    fn careful(&mut self, part: Part, work: impl FnOnce(&mut Self)) {
        let before = self.broken.get(&part).copied();
        if before.is_some_and(|(_, next)| Instant::now() < next) {
            return;
        }
        let is_fine = catch_unwind(AssertUnwindSafe(|| work(self))).is_ok();
        if is_fine && before.is_none() {
            return;
        }
        if is_fine {
            self.broken.remove(&part);
        } else {
            let times = before.map_or(1, |(times, _)| (times + 1).min(10));
            let pause = Duration::from_secs(10) * 2u32.pow(times - 1);
            let next = Instant::now() + pause.min(COPY_AT_MOST);
            self.broken.insert(part, (times, next));
            // Nobody knows what state this was left in.
            self.access = Access::new(&self.app.places.home);
        }
        let _ = Status::change(&self.app.places.home, |status| {
            if is_fine {
                status.broken.remove(&part);
            } else {
                status.broken.insert(part);
            }
        });
    }

    fn home(&self) -> &std::path::Path {
        &self.app.places.home
    }

    fn step(&mut self, wishes: Wishes) {
        // Only this program knows its codes for other computers.
        self.app.watch_guests(false);
        let is_mine = self.is_my_turn();
        if !is_mine && (wishes.changed || wishes.copy) {
            // Ask the program whose turn it is.
            let what = if wishes.copy { "copy" } else { "look" };
            let _ = files::replace(&self.wake_file(), format!("{what} {}", now_ms()).as_bytes());
            return;
        }
        if !is_mine {
            return;
        }
        let asked = self.read_wake();
        let copy = wishes.copy || asked.starts_with(b"copy");
        let Ok((opened, _)) = self.access.open() else {
            return;
        };
        let heights = opened.store.heights();
        let now = Instant::now();
        if heights != self.heights || wishes.changed || !asked.is_empty() {
            self.heights = heights;
            self.changed = Some(now);
        }
        let settled = self.changed.is_some_and(|at| now - at >= SETTLE);
        if settled {
            self.changed = None;
        }
        if settled || now >= self.folder_at {
            self.careful(Part::Folder, Self::folder);
            self.careful(Part::History, Self::history);
        }
        if settled || self.broken.contains_key(&Part::Agents) {
            self.careful(Part::Agents, Self::agents);
        }
        if settled && self.failed == 0 {
            self.copy_at = now;
        }
        if copy || now >= self.copy_at {
            self.careful(Part::Copy, Self::copy);
        }
        if now >= self.chats_at {
            self.careful(Part::Chats, Self::chats);
        }
        if now >= self.sync_at {
            self.careful(Part::Sync, Self::sync);
        }
    }

    fn wake_file(&self) -> PathBuf {
        self.home().join("wake")
    }

    /// What another program asked for since the last time, or nothing.
    fn read_wake(&mut self) -> Vec<u8> {
        let now = files::read(&self.wake_file(), 100).ok().flatten();
        let now = now.unwrap_or_default();
        if now == self.wake {
            return Vec::new();
        }
        self.wake.clone_from(&now);
        now
    }

    /// Whether this program does the work. It keeps the lock until it ends, and leaves a sign
    /// that it is still working. A program that sleeps could otherwise block the work forever.
    fn is_my_turn(&mut self) -> bool {
        let sign = self.home().join("worker");
        if self.turn.is_none() {
            if !self.home().is_dir() {
                return false;
            }
            self.turn = lock(&self.home().join("worker.lock"), Duration::ZERO).ok();
            if self.turn.is_none() {
                let last = std::fs::metadata(&sign).and_then(|m| m.modified());
                let age = last.map(|t| SystemTime::now().duration_since(t).unwrap_or_default());
                return age.map_or(true, |age| age > SILENT);
            }
        }
        if self.signed.is_none_or(|at| at.elapsed() >= SIGN_EVERY) {
            let _ = files::replace(&sign, now_ms().to_string().as_bytes());
            self.signed = Some(Instant::now());
        }
        true
    }

    /// Run a part of the work with the newest state of the brain.
    fn with<T>(&mut self, work: impl FnOnce(&Inner, &mut Brain) -> Answer<T>) -> Answer<T> {
        let app = self.app.clone();
        app.with(&mut self.access, |brain| work(&app, brain))
    }

    fn folder(&mut self) {
        self.folder_at = Instant::now() + FOLDER_EVERY;
        let mut seen = std::mem::take(&mut self.seen);
        let last = &mut seen;
        let _ = self.with(|app, brain| {
            // Agents can write there, too. So the choice for what they learn counts here as well.
            let ask = brain.config.asks_about_facts();
            let result = folder::sync_again(brain.store, &app.places.brain, last, ask);
            let (problem, files) = match result {
                Ok(None) => return Ok(()),
                Ok(Some(report)) if report.busy => return Ok(()),
                Ok(Some(report)) => {
                    let count = report.problems.len();
                    let files = report.problems.into_iter().map(|p| FileProblem {
                        path: p.path,
                        message: p.message,
                    });
                    let mut files: Vec<FileProblem> = files.take(MAX_PROBLEMS).collect();
                    if count > files.len() {
                        files.push(FileProblem {
                            path: String::new(),
                            message: format!(
                                "There are {} more files with problems like these.",
                                count - files.len()
                            ),
                        });
                    }
                    (None, files)
                }
                Err(e) => (Some(ApiError::from(e)), Vec::new()),
            };
            let old = Status::load(&app.places.home)?;
            if old.folder_problem != problem || old.files != files {
                Status::change(&app.places.home, |status| {
                    status.folder_problem = problem;
                    status.files = files;
                })?;
            }
            Ok(())
        });
        self.seen = seen;
    }

    fn history(&mut self) {
        if Instant::now() < self.history_at {
            return;
        }
        let recorded = std::mem::take(&mut self.recorded);
        let result = self.with(|app, brain| {
            let heights = brain.store.heights();
            let is_done = heights == recorded || app.record_history(brain)?;
            Ok(is_done.then_some(heights))
        });
        match result {
            Ok(Some(heights)) => self.recorded = heights,
            // It does not hurry, because all versions are in the brain anyway.
            _ => self.history_at = Instant::now() + HISTORY_PAUSE,
        }
    }

    fn agents(&mut self) {
        let _ = self.with(|app, brain| app.refresh_agents(brain));
    }

    fn copy(&mut self) {
        self.copy_at = Instant::now() + COPY_EVERY;
        let app = self.app.clone();
        app.signal.tell(|w| w.copying = true);
        // Also if this computer is shut out.
        let result = app.with_any(&mut self.access, |brain| {
            if brain.config.place.is_none() {
                return Ok(true);
            }
            app.bring_copy_up_to_date(brain, true)
        });
        app.signal.tell(|w| w.copying = false);
        match result {
            Ok(true) => self.failed = 0,
            // Somebody else is doing it. See soon whether that was enough.
            Ok(false) => self.copy_at = Instant::now() + Duration::from_secs(5),
            Err(_) => {
                self.failed = (self.failed + 1).min(10);
                let pause = COPY_EVERY * 2u32.pow(self.failed - 1);
                self.copy_at = Instant::now() + pause.min(COPY_AT_MOST);
            }
        }
    }

    fn sync(&mut self) {
        let start = Instant::now();
        let mut found = std::mem::take(&mut self.found);
        let last = &mut found;
        let result = self.with(|app, brain| app.sync_agents(brain, last));
        self.found = found;
        let pause = match result {
            Ok(sync::Next::Soon) => SYNC_AGAIN,
            _ => SYNC_EVERY,
        };
        // An agent with very many files must not keep this computer busy all the time.
        self.sync_at = Instant::now() + pause.max(start.elapsed() * 20);
    }

    fn chats(&mut self) {
        let start = Instant::now();
        let _ = self.with(|app, brain| app.save_chats(brain, false));
        // Huge chats must not keep this computer busy all the time.
        self.chats_at = Instant::now() + CHATS_EVERY.max(start.elapsed() * 10);
    }
}
