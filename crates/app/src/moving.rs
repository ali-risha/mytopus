//! A new brain takes the place of the one that is here.
//!
//! That needs several steps, and the power can fail between any two of them. So a note on the disk
//! says what is being done. Whoever finds it later brings the move to its end if the new brain has
//! its place already, and otherwise takes back what was done. In between, nothing is thrown away.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mytopus_core::store::{Lock, Store, StoreError, lock, now_ms};
use mytopus_core::{files, folder, keychain};
use serde::{Deserialize, Serialize};

use crate::config::{Config, Status};
use crate::error::{Answer, ApiError};

/// What makes a brain on this computer: the changes and the key.
const VAULT: &str = "vault";
const KEY: &str = "device.json";
/// The notes about the readable folder. They stay when a new brain moves in. If it is the same
/// brain, they say which files belong to something that was deleted in the meantime. Those of
/// another brain are ignored.
const CHECKOUT: &str = "checkout.json";
const NOTE: &str = "moving.json";

/// How it was before.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Before {
    /// The name of the folder for the old brain.
    aside: String,
    /// The new brain, see [`Store::local_id`].
    new: Option<String>,
    had_vault: bool,
    had_key: bool,
    /// The new brain has everything from the old one. So the settings still fit.
    goes_on: bool,
    config: Config,
    status: Status,
}

/// A move that has begun.
pub(crate) struct Move {
    home: PathBuf,
    /// Where the new brain was made.
    room: PathBuf,
    before: Before,
    /// The name of a new password in the keychain.
    pub(crate) secret: Option<String>,
}

/// Nobody can write into the brain in this folder, or into its chats, as long as this lives.
/// `held` is the first half of it, if somebody has that already.
pub(crate) fn hold_still(home: &Path, held: Option<Lock>, wait: Duration) -> Answer<[Lock; 2]> {
    let changes = match held {
        Some(lock) => lock,
        None => lock(&home.join("lock"), wait)?,
    };
    Ok([changes, lock(&home.join("chats.lock"), wait)?])
}

impl Move {
    /// Nothing is moved yet, but from now on it is known that something could be.
    pub(crate) fn begin(home: &Path, room: &Path, goes_on: bool) -> Answer<Self> {
        if Self::is_noted(home) {
            // Its note is the only one that knows how it was before.
            return Err(StoreError::Busy.into());
        }
        let new = Store::local_id(room)?.ok_or(StoreError::Missing)?;
        let before = Before {
            aside: format!("old-{}", now_ms()),
            new: Some(new),
            had_vault: home.join(VAULT).exists(),
            had_key: home.join(KEY).exists(),
            goes_on,
            config: Config::load(home)?,
            status: Status::load(home)?,
        };
        let note = home.join(NOTE);
        let text = serde_json::to_vec(&before).expect("settings are valid JSON");
        files::replace(&note, &text).map_err(|e| ApiError::file(&note, &e))?;
        Ok(Self::new(home, room, before))
    }

    fn new(home: &Path, room: &Path, before: Before) -> Self {
        Self {
            home: home.into(),
            room: room.into(),
            before,
            secret: None,
        }
    }

    pub(crate) fn is_noted(home: &Path) -> bool {
        home.join(NOTE).exists()
    }

    /// A move that somebody has begun and that never came to its end.
    pub(crate) fn find(home: &Path, room: &Path) -> Answer<Option<Self>> {
        let note = home.join(NOTE);
        let failed = |e| ApiError::file(&note, &e);
        let Some(data) = files::read(&note, 64 << 20).map_err(failed)? else {
            return Ok(None);
        };
        match serde_json::from_slice(&data) {
            Ok(before) => Ok(Some(Self::new(home, room, before))),
            // Mytopus never leaves half a file, so nobody can know what this was. But maybe it helps
            // somebody who looks for an old brain.
            Err(_) => {
                let other = home.join(format!("moving-{}.json", now_ms()));
                rename_soon(&note, &other).map_err(failed).map(|()| None)
            }
        }
    }

    fn aside(&self) -> PathBuf {
        self.home.join(&self.before.aside)
    }

    pub(crate) fn goes_on(&self) -> bool {
        self.before.goes_on
    }

    /// The key and the changes of different brains are never there together, and only the changes
    /// make the brain exist. So they go first and come last.
    pub(crate) fn put_old_aside(&self) -> Answer<()> {
        let (home, aside) = (&self.home, self.aside());
        if !self.before.had_vault && !self.before.had_key {
            return Ok(());
        }
        let notes = home.join(CHECKOUT);
        let copy = || match notes.exists() {
            true => fs::copy(&notes, aside.join(CHECKOUT)).map(|_| ()),
            false => Ok(()),
        };
        let made = files::private_dir(&aside).and_then(|()| copy());
        made.map_err(|e| in_use(home, &e))?;
        for name in [VAULT, KEY] {
            self.rename_if_there(home, &aside, name)?;
        }
        Ok(())
    }

    pub(crate) fn bring_key(&self) -> Answer<()> {
        self.rename(&self.room, &self.home, KEY)
    }

    /// With this, the new brain is there.
    pub(crate) fn bring_vault(&self) -> Answer<()> {
        self.make_way()?;
        self.rename(&self.room, &self.home, VAULT)
    }

    /// While there is no brain, a program that still had the old one open can have written a file
    /// where it was. That is not a brain, but it is in the way.
    fn make_way(&self) -> Answer<()> {
        let (vault, aside) = (self.home.join(VAULT), self.aside());
        if !vault.exists() || Store::exists(&self.home) {
            return Ok(());
        }
        let to = aside.join(format!("{VAULT}-{}", now_ms()));
        let made = files::private_dir(&aside).and_then(|()| rename_soon(&vault, &to));
        made.map_err(|e| in_use(&self.home, &e))
    }

    fn rename_if_there(&self, from: &Path, to: &Path, name: &str) -> Answer<()> {
        match from.join(name).exists() {
            true => self.rename(from, to, name),
            false => Ok(()),
        }
    }

    fn rename(&self, from: &Path, to: &Path, name: &str) -> Answer<()> {
        rename_soon(&from.join(name), &to.join(name)).map_err(|e| in_use(&self.home, &e))
    }

    /// Whether the new brain has its place.
    pub(crate) fn is_done(&self) -> Answer<bool> {
        Ok(self.before.new.is_some() && Store::local_id(&self.home)? == self.before.new)
    }

    /// Everything is as it was before, and the new brain is in its room again. This can be done
    /// again if it did not come to its end.
    pub(crate) fn take_back(&self) -> Answer<()> {
        let (home, aside) = (&self.home, self.aside());
        let is_old_key_away = !self.before.had_key || aside.join(KEY).exists();
        if is_old_key_away && home.join(KEY).exists() {
            files::private_dir(&self.room).map_err(|e| ApiError::file(&self.room, &e))?;
            self.rename(home, &self.room, KEY)?;
        }
        if aside.join(VAULT).exists() {
            self.make_way()?;
        }
        for name in [KEY, VAULT] {
            self.rename_if_there(&aside, home, name)?;
        }
        // Only what was really changed. Something else could be busy with the settings.
        let (old, new) = (&self.before.config, Config::load(home)?);
        if new != *old {
            Config::change(home, |config| *config = old.clone())?;
        }
        if Status::load(home)? != self.before.status {
            Status::change(home, |status| *status = self.before.status.clone())?;
        }
        let name = self.secret.clone().or(new.place_secret);
        self.forget_password(name.filter(|name| old.place_secret.as_ref() != Some(name)));
        // Without this, only less would be known about files that somebody left in the folder.
        let _ = folder::stay(home);
        let _ = fs::remove_file(aside.join(CHECKOUT));
        let _ = fs::remove_dir(&aside);
        self.forget()
    }

    /// Nobody knows any more what the password of the old place is for.
    pub(crate) fn finish(&self) -> Answer<()> {
        let new = Config::load(&self.home)?.place_secret;
        let old = self.before.config.place_secret.clone();
        self.forget_password(old.filter(|name| new.as_ref() != Some(name)));
        self.forget()
    }

    fn forget_password(&self, name: Option<String>) {
        if let (Some(name), Ok(keychain)) = (name, keychain::open(&self.home)) {
            let _ = keychain.delete(&name);
        }
    }

    fn forget(&self) -> Answer<()> {
        let note = self.home.join(NOTE);
        soon(|| files::remove(&note)).map_err(|e| ApiError::file(&note, &e))
    }
}

/// Another program does not let go of a file of the old brain.
fn in_use(home: &Path, error: &io::Error) -> ApiError {
    ApiError::file(home, error).hint(
        "Close the AI agents that are running, because they may still use the old brain. Then try \
         again.",
    )
}

/// Rename something that another program may be reading just now.
fn rename_soon(from: &Path, to: &Path) -> io::Result<()> {
    soon(|| fs::rename(from, to))
}

/// Try again while another program is reading a file.
fn soon(work: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match work() {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A brain that says whose it is.
    fn write_brain(dir: &Path, name: &str) {
        fs::create_dir_all(dir.join(VAULT)).unwrap();
        fs::write(dir.join(VAULT).join("local-id"), name).unwrap();
        fs::write(dir.join(VAULT).join("genesis.json"), name).unwrap();
        fs::write(dir.join(KEY), name).unwrap();
    }

    fn read_brain(dir: &Path) -> [Option<String>; 2] {
        let read = |path: PathBuf| fs::read_to_string(path).ok();
        [read(dir.join(VAULT).join("local-id")), read(dir.join(KEY))]
    }

    fn change_settings(home: &Path) {
        Config::change(home, |config| config.language = "new".into()).unwrap();
    }

    /// The power fails after any of the steps, and maybe again while they are taken back.
    #[test]
    fn a_power_cut_loses_no_brain() {
        for has_old in [true, false] {
            for steps in 0..=4 {
                for is_room_left in [true, false] {
                    let temp = tempfile::tempdir().unwrap();
                    let (home, room) = (temp.path().join("home"), temp.path().join("home/room"));
                    write_brain(&room, "new");
                    fs::write(home.join("keychain"), "file\n").unwrap();
                    Config::change(&home, |config| config.language = "old".into()).unwrap();
                    if has_old {
                        write_brain(&home, "old");
                    }
                    let moving = Move::begin(&home, &room, false).unwrap();
                    let all: [&dyn Fn(); 4] = [
                        &|| moving.put_old_aside().unwrap(),
                        &|| moving.bring_key().unwrap(),
                        &|| change_settings(&home),
                        &|| moving.bring_vault().unwrap(),
                    ];
                    all.iter().take(steps).for_each(|step| step());
                    if !is_room_left {
                        fs::remove_dir_all(&room).unwrap();
                    }

                    let case = format!("old: {has_old}, steps: {steps}, room: {is_room_left}");
                    let found = Move::find(&home, &room).unwrap().unwrap();
                    assert_eq!(found.is_done().unwrap(), steps == 4, "{case}");
                    let brain = |name: &str| [Some(name.to_owned()), Some(name.to_owned())];
                    if steps == 4 {
                        found.finish().unwrap();
                        assert_eq!(read_brain(&home), brain("new"), "{case}");
                        assert_eq!(Config::load(&home).unwrap().language, "new", "{case}");
                        if has_old {
                            assert_eq!(read_brain(&found.aside()), brain("old"), "{case}");
                        }
                    } else {
                        found.take_back().unwrap();
                        let old = if has_old { brain("old") } else { [None, None] };
                        assert_eq!(read_brain(&home), old, "{case}");
                        assert_eq!(Config::load(&home).unwrap().language, "old", "{case}");
                        assert!(!found.aside().exists(), "{case}");
                        if is_room_left {
                            assert_eq!(read_brain(&room), brain("new"), "{case}");
                        }
                        // Once more does no harm.
                        found.take_back().unwrap();
                        assert_eq!(read_brain(&home), old, "{case}");
                    }
                    assert!(!Move::is_noted(&home), "{case}");
                }
            }
        }
    }

    /// Between the two parts of the old brain, and between those of the way back.
    #[test]
    fn a_power_cut_between_the_halves() {
        for moved in [&[VAULT][..], &[KEY], &[VAULT, KEY]] {
            let temp = tempfile::tempdir().unwrap();
            let (home, room) = (temp.path().join("home"), temp.path().join("home/room"));
            write_brain(&home, "old");
            write_brain(&room, "new");
            fs::write(home.join("keychain"), "file\n").unwrap();
            let moving = Move::begin(&home, &room, true).unwrap();
            let aside = moving.aside();
            fs::create_dir(&aside).unwrap();
            for name in moved {
                fs::rename(home.join(name), aside.join(name)).unwrap();
            }
            let found = Move::find(&home, &room).unwrap().unwrap();
            assert!(!found.is_done().unwrap() && found.goes_on());
            found.take_back().unwrap();
            let whole = |name: &str| [Some(name.to_owned()), Some(name.to_owned())];
            assert_eq!(read_brain(&home), whole("old"), "{moved:?}");
            assert_eq!(read_brain(&room), whole("new"), "{moved:?}");
        }
    }

    /// A program that still had the old brain open writes where it was.
    #[test]
    fn something_is_in_the_way() {
        for has_old in [true, false] {
            for goes_back in [true, false] {
                let temp = tempfile::tempdir().unwrap();
                let (home, room) = (temp.path().join("home"), temp.path().join("home/room"));
                write_brain(&room, "new");
                fs::write(home.join("keychain"), "file\n").unwrap();
                if has_old {
                    write_brain(&home, "old");
                }
                let moving = Move::begin(&home, &room, false).unwrap();
                moving.put_old_aside().unwrap();
                moving.bring_key().unwrap();
                fs::create_dir_all(home.join(VAULT).join("keys")).unwrap();
                fs::write(home.join(VAULT).join("keys/one"), "key").unwrap();
                assert!(!moving.is_done().unwrap());
                let whole = |name: &str| [Some(name.to_owned()), Some(name.to_owned())];
                if goes_back {
                    moving.take_back().unwrap();
                    assert_eq!(read_brain(&room), whole("new"));
                    if has_old {
                        assert_eq!(read_brain(&home), whole("old"));
                    }
                } else {
                    moving.bring_vault().unwrap();
                    assert!(moving.is_done().unwrap());
                    assert_eq!(read_brain(&home), whole("new"));
                }
                if has_old || !goes_back {
                    assert!(!home.join(VAULT).join("keys").exists());
                }
            }
        }
    }

    /// The old brain was thrown away before the note was. The new one stays in any case.
    #[test]
    fn the_old_brain_is_not_needed_any_more() {
        let temp = tempfile::tempdir().unwrap();
        let (home, room) = (temp.path().join("home"), temp.path().join("home/room"));
        write_brain(&home, "old");
        write_brain(&room, "new");
        let moving = Move::begin(&home, &room, false).unwrap();
        // The only note about the old state is never replaced by another one.
        assert!(Move::begin(&home, &room, false).is_err());
        moving.put_old_aside().unwrap();
        moving.bring_key().unwrap();
        // Without a key, a brain is worth nothing.
        assert!(moving.bring_key().is_err());
        moving.bring_vault().unwrap();
        fs::remove_dir_all(moving.aside()).unwrap();
        assert!(
            Move::find(&home, &room)
                .unwrap()
                .unwrap()
                .is_done()
                .unwrap()
        );
    }

    #[test]
    fn a_note_that_nobody_can_read() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join(NOTE), "{").unwrap();
        let found = Move::find(temp.path(), &temp.path().join("room")).unwrap();
        assert!(found.is_none() && !Move::is_noted(temp.path()));
        let left = fs::read_dir(temp.path()).unwrap().map(Result::unwrap);
        assert_eq!(
            left.filter(|e| fs::read(e.path()).unwrap() == b"{").count(),
            1
        );
    }
}
