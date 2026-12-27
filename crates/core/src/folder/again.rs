//! Looking at the brain folder again and again. Most of the time nothing has changed, and then it
//! should cost next to nothing, however large the brain is.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{FolderError, MAX_DEPTH, MAX_SCAN, Report, Stat, TIME_IS_VAGUE_MS, stat_of, sync_with};
use crate::ids::DeviceId;
use crate::store::{Store, now_ms};

/// Files with problems are tried again so often, although nothing has changed.
const TRY_AGAIN: Duration = Duration::from_secs(60);

/// What was there the last time, when nothing was left to do.
#[derive(Default)]
pub struct Last(Option<Settled>);

struct Settled {
    dir: PathBuf,
    heights: BTreeMap<DeviceId, u64>,
    files: BTreeMap<PathBuf, Stat>,
    until: Option<Instant>,
}

impl Settled {
    fn is_still_so(&self, store: &Store, dir: &Path, files: &BTreeMap<PathBuf, Stat>) -> bool {
        self.dir == dir
            && self.until.is_none_or(|until| Instant::now() < until)
            && self.heights == store.heights()
            && self.files == *files
    }
}

/// Like [`sync`](super::sync), but `None` if nothing has changed since the last time. `ask` lets
/// everything wait for the person, also what would count at once otherwise.
pub fn sync_again(
    store: &mut Store,
    dir: &Path,
    last: &mut Last,
    ask: bool,
) -> Result<Option<Report>, FolderError> {
    // This comes first. A file that is changed while we work looks new the next time.
    let now = now_ms();
    let mut files = BTreeMap::new();
    let is_seen = look(dir, 0, &mut files).is_ok();
    if is_seen && let Some(settled) = &last.0 {
        store.refresh()?;
        if settled.is_still_so(store, dir, &files) {
            return Ok(None);
        }
    }
    last.0 = None;
    let report = sync_with(store, dir, ask)?;
    // A file could change again within its last moment without looking different.
    let is_vague = |stat: &Stat| (now - stat.time / 1_000_000).abs() <= TIME_IS_VAGUE_MS;
    let is_quiet = !report.busy && !report.unfinished && report.taken == 0 && report.written == 0;
    if is_seen && is_quiet && !files.values().any(is_vague) {
        last.0 = Some(Settled {
            dir: dir.to_owned(),
            heights: store.heights(),
            files,
            until: (!report.problems.is_empty()).then(|| Instant::now() + TRY_AGAIN),
        });
    }
    Ok(Some(report))
}

/// Size and time of all files. This does not open any of them. Links count as themselves, so one
/// that takes the place of a file is noticed.
fn look(folder: &Path, depth: usize, files: &mut BTreeMap<PathBuf, Stat>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let found = entry.metadata()?;
        if found.is_dir() {
            if depth < MAX_DEPTH {
                look(&entry.path(), depth + 1, files)?;
            }
            continue;
        }
        if files.len() >= 2 * MAX_SCAN {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        files.insert(entry.path(), stat_of(&found));
    }
    Ok(())
}
