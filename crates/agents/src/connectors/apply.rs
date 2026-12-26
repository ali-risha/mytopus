//! Writes a [`Plan`]: all of it, or nothing.

use std::collections::BTreeSet;
use std::fs::{self, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::files::{self, Temporary, failed, unknown};
use crate::{AgentError, Change, Plan};

/// Writes a plan. If anything goes wrong, everything that was already written is put back, and the
/// error says why.
///
/// The first time a file of the person is changed, a copy of it goes into `backup_dir` (see
/// [`backup_file`]), which is made if it is missing. Later changes keep that first copy, so use one
/// folder for each connected agent, and empty it after disconnecting that agent.
///
/// Hold the lock of Mytopus from planning until this returns. Two plans at the same time can't
/// damage a file, but one of them could undo what the other one did.
pub fn apply(plan: &Plan, backup_dir: &Path) -> Result<(), AgentError> {
    run(plan, backup_dir, &mut |_, _| Ok(()))
}

/// Where [`apply`] keeps the copy of a file.
pub fn backup_file(backup_dir: &Path, original: &Path) -> PathBuf {
    let name: String = original
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(60)
        .collect();
    let number = files::hash(original.as_os_str().as_encoded_bytes());
    let number = number.get(..12).unwrap_or(&number);
    backup_dir.join(format!("{number}-{name}"))
}

/// The moments at which a test lets something go wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    Backup,
    MakeFolder,
    BeforeWriting,
    BeforeReplacing,
    BeforeChecking,
    AfterChecking,
}

type Watch<'a> = &'a mut dyn FnMut(Moment, &Path) -> io::Result<()>;

/// A change with what the file system said about the file before.
struct Job<'a> {
    change: &'a Change,
    old: Option<Metadata>,
    places: &'a [PathBuf],
}

impl Job<'_> {
    /// Nothing may have changed since the plan was made: not the file, and not the folders above it.
    fn check(&self) -> Result<(), AgentError> {
        let path = &self.change.path;
        files::guard(path, self.places)?;
        if files::read(path)? != self.change.before {
            return Err(AgentError::Changed(path.clone()));
        }
        Ok(())
    }
}

fn run(plan: &Plan, backup_dir: &Path, watch: Watch) -> Result<(), AgentError> {
    let jobs = prepare(plan)?;
    for job in &jobs {
        if job.change.before.is_some() && !plan.own.contains(&job.change.path) {
            back_up(job, backup_dir, watch)?;
        }
    }
    let mut folders = Vec::new();
    let mut touched = Vec::new();
    let result = make_folders(&jobs, &mut folders, watch).and_then(|()| {
        jobs.iter()
            .try_for_each(|job| write(job, &mut touched, watch))
    });
    if let Err(error) = result {
        let mut problem = None;
        for job in touched.iter().rev() {
            if let Err(why) = put_back(job.change, job.old.as_ref()) {
                problem.get_or_insert((job.change.path.clone(), why));
            }
        }
        for folder in folders.iter().rev() {
            // Not empty means that another program uses it by now.
            let _ = fs::remove_dir(folder);
        }
        return Err(match problem {
            None => error,
            Some((path, why)) => {
                let copy = backup_file(backup_dir, &path);
                let help = format!(
                    "The old content could not be put back ({why}). A copy of it is in {}",
                    copy.display()
                );
                failed(&path, io::Error::new(why.kind(), help))
            }
        });
    }
    remove_empty_folders(plan);
    Ok(())
}

/// Checks everything that can be checked before the first byte is written.
fn prepare(plan: &Plan) -> Result<Vec<Job<'_>>, AgentError> {
    let mut seen = BTreeSet::new();
    let mut jobs = Vec::new();
    for change in &plan.changes {
        let path = &change.path;
        if !seen.insert(path) {
            return Err(unknown(path, "it would be changed twice"));
        }
        let mut job = Job {
            change,
            old: None,
            places: &plan.places,
        };
        job.check()?;
        job.old = files::look(path)?;
        if job.old.is_some() {
            // Fails if the file is write-protected or another program holds it.
            OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(|error| failed(path, error))?;
        }
        jobs.push(job);
    }
    Ok(jobs)
}

fn back_up(job: &Job, backup_dir: &Path, watch: Watch) -> Result<(), AgentError> {
    let target = backup_file(backup_dir, &job.change.path);
    let Some(before) = &job.change.before else {
        return Ok(());
    };
    if files::look(&target)?.is_some() {
        return Ok(());
    }
    // The copy may hold logins, so nobody else gets to read it, whatever the original allows.
    watch(Moment::Backup, &target)
        .and_then(|()| files::make_private_folder(backup_dir))
        .and_then(|()| Temporary::write(&target, before, None))
        .and_then(Temporary::put)
        .map_err(|error| failed(&target, error))
}

fn make_folders(jobs: &[Job], made: &mut Vec<PathBuf>, watch: Watch) -> Result<(), AgentError> {
    for job in jobs.iter().filter(|job| job.change.after.is_some()) {
        let mut missing = Vec::new();
        for folder in job.change.path.ancestors().skip(1) {
            if files::look(folder)?.is_some() {
                break;
            }
            missing.push(folder);
        }
        for folder in missing.into_iter().rev() {
            watch(Moment::MakeFolder, folder)
                .and_then(|()| files::make_private_folder(folder))
                .map_err(|error| failed(folder, error))?;
            made.push(folder.to_owned());
        }
    }
    Ok(())
}

/// Writes one file. It is in `touched` from the moment on when it may have to be put back.
fn write<'a>(
    job: &'a Job<'a>,
    touched: &mut Vec<&'a Job<'a>>,
    watch: Watch,
) -> Result<(), AgentError> {
    let path = &job.change.path;
    let fail = |error| failed(path, error);
    watch(Moment::BeforeWriting, path).map_err(fail)?;
    match &job.change.after {
        Some(after) => {
            let new = Temporary::write(path, after, job.old.as_ref()).map_err(fail)?;
            watch(Moment::BeforeReplacing, path).map_err(fail)?;
            job.check()?;
            touched.push(job);
            new.put().map_err(fail)?;
        }
        None => {
            watch(Moment::BeforeReplacing, path).map_err(fail)?;
            job.check()?;
            touched.push(job);
            fs::remove_file(path).map_err(fail)?;
        }
    }
    watch(Moment::BeforeChecking, path).map_err(fail)?;
    if files::read(path)? != job.change.after {
        return Err(AgentError::Changed(path.clone()));
    }
    watch(Moment::AfterChecking, path).map_err(fail)
}

/// Gives a file its old content back. If another program has changed it in the meantime, that
/// program's version stays.
fn put_back(change: &Change, old: Option<&Metadata>) -> io::Result<()> {
    let path = &change.path;
    let now = files::read(path).map_err(|error| match error {
        AgentError::Io { source, .. } => source,
        other => io::Error::other(other.to_string()),
    })?;
    if now == change.before || (now.is_some() && now != change.after) {
        return Ok(());
    }
    match &change.before {
        Some(before) => Temporary::write(path, before, old)?.put(),
        None => fs::remove_file(path),
    }
}

fn remove_empty_folders(plan: &Plan) {
    let mut folders = plan.cleanup.clone();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    for folder in folders {
        let real = fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir());
        // A folder above the agent's own one was made only to put that one into it.
        let above = plan.places.iter().any(|place| place.starts_with(&folder));
        if real && (above || files::guard(&folder, &plan.places).is_ok()) {
            // This only works for an empty folder. One with something in it stays.
            let _ = fs::remove_dir(&folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Place {
        root: tempfile::TempDir,
        agent: PathBuf,
        backups: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let agent = root.path().join("agent é");
            let backups = root.path().join("own/backups/agent");
            fs::create_dir(&agent).unwrap();
            Self {
                root,
                agent,
                backups,
            }
        }

        fn plan(&self, changes: &[(&str, Option<&str>, Option<&str>)]) -> Plan {
            Plan {
                changes: changes
                    .iter()
                    .map(|(name, before, after)| Change {
                        path: self.agent.join(name),
                        before: before.map(Into::into),
                        after: after.map(Into::into),
                        why: "test".into(),
                    })
                    .collect(),
                places: vec![self.agent.clone()],
                ..Plan::default()
            }
        }

        /// Everything below the whole test folder.
        fn all(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
            walkdir::WalkDir::new(self.root.path())
                .into_iter()
                .map(|entry| {
                    let entry = entry.unwrap();
                    let data = entry
                        .file_type()
                        .is_file()
                        .then(|| fs::read(entry.path()).unwrap());
                    (entry.into_path(), data)
                })
                .collect()
        }

        fn agent_files(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
            let mut all = self.all();
            all.retain(|path, _| path.starts_with(&self.agent));
            all
        }
    }

    /// A link to a folder that works without special rights on every system.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let done = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([link, target])
                .output()
                .unwrap();
            assert!(done.status.success());
        }
    }

    #[test]
    fn writes_changes_and_removes() {
        let place = Place::new();
        fs::write(place.agent.join("a"), "old").unwrap();
        fs::write(place.agent.join("gone"), "x").unwrap();
        let plan = place.plan(&[
            ("a", Some("old"), Some("new")),
            ("deep/er/b", None, Some("b")),
            ("gone", Some("x"), None),
        ]);
        apply(&plan, &place.backups).unwrap();
        assert_eq!(fs::read(place.agent.join("a")).unwrap(), b"new");
        assert_eq!(fs::read(place.agent.join("deep/er/b")).unwrap(), b"b");
        assert!(!place.agent.join("gone").exists());
        let copy = |name| backup_file(&place.backups, &place.agent.join(name));
        assert_eq!(fs::read(copy("a")).unwrap(), b"old");
        assert_eq!(fs::read(copy("gone")).unwrap(), b"x");
        assert_eq!(fs::read_dir(&place.backups).unwrap().count(), 2);

        // The copy from before the first change stays.
        apply(
            &place.plan(&[("a", Some("new"), Some("newer"))]),
            &place.backups,
        )
        .unwrap();
        assert_eq!(fs::read(copy("a")).unwrap(), b"old");
    }

    #[test]
    fn our_own_files_need_no_backup() {
        let place = Place::new();
        fs::write(place.agent.join("a"), "old").unwrap();
        let mut plan = place.plan(&[("a", Some("old"), Some("new"))]);
        plan.own.push(place.agent.join("a"));
        apply(&plan, &place.backups).unwrap();
        assert!(!place.backups.exists());
    }

    #[test]
    fn a_file_that_changed_meanwhile_is_left_alone() {
        let place = Place::new();
        fs::write(place.agent.join("a"), "mine").unwrap();
        let before = place.all();
        for plan in [
            place.plan(&[("b", None, Some("b")), ("a", Some("old"), Some("new"))]),
            place.plan(&[("b", None, Some("b")), ("a", None, Some("new"))]),
            place.plan(&[("b", None, Some("b")), ("c", Some("old"), None)]),
        ] {
            let error = apply(&plan, &place.backups).unwrap_err();
            assert!(matches!(error, AgentError::Changed(_)), "{error}");
            assert_eq!(place.all(), before);
        }
    }

    #[test]
    fn nothing_outside_of_the_agents_places_is_written() {
        let place = Place::new();
        let before = place.all();
        for name in ["../x", "a/../../x"] {
            assert!(apply(&place.plan(&[(name, None, Some("x"))]), &place.backups).is_err());
        }
        let mut plan = place.plan(&[("a", None, Some("x"))]);
        plan.places = vec![
            place.agent.join("sub"),
            PathBuf::new(),
            PathBuf::from("agent é"),
        ];
        assert!(apply(&plan, &place.backups).is_err());
        let twice = place.plan(&[("a", None, Some("x")), ("a", None, Some("y"))]);
        assert!(apply(&twice, &place.backups).is_err());
        assert_eq!(place.all(), before);
    }

    #[test]
    fn links_that_lead_out_are_not_followed() {
        let place = Place::new();
        let outside = place.root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        link_folder(&outside, &place.agent.join("skills"));
        for name in ["skills/a", "skills/b/a", "skills"] {
            let error = apply(&place.plan(&[(name, None, Some("x"))]), &place.backups).unwrap_err();
            assert!(matches!(error, AgentError::Link(_)), "{error}");
        }
        // Also when its target is gone.
        fs::remove_dir(&outside).unwrap();
        let error = apply(
            &place.plan(&[("skills/a", None, Some("x"))]),
            &place.backups,
        )
        .unwrap_err();
        assert!(matches!(error, AgentError::Link(_)), "{error}");
        assert!(!outside.exists());

        // The agent's folder itself may be a link: the agent uses it that way too.
        let real = place.root.path().join("real");
        fs::create_dir(&real).unwrap();
        let linked = place.root.path().join("linked");
        link_folder(&real, &linked);
        let mut plan = place.plan(&[]);
        plan.places = vec![linked.clone()];
        for name in ["a", "new/deep/b"] {
            plan.changes.push(Change {
                path: linked.join(name),
                before: None,
                after: Some(b"x".to_vec()),
                why: String::new(),
            });
        }
        apply(&plan, &place.backups).unwrap();
        assert_eq!(fs::read(real.join("a")).unwrap(), b"x");
        assert_eq!(fs::read(real.join("new/deep/b")).unwrap(), b"x");
        plan.cleanup = vec![linked.join("new"), linked.join("new/deep")];
        for change in &mut plan.changes {
            std::mem::swap(&mut change.before, &mut change.after);
        }
        apply(&plan, &place.backups).unwrap();
        assert_eq!(fs::read_dir(&real).unwrap().count(), 0);
    }

    #[test]
    fn a_linked_file_is_not_replaced() {
        let place = Place::new();
        let target = place.root.path().join("dotfile");
        fs::write(&target, "old").unwrap();
        let link = place.agent.join("a");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(&target, &link).is_err() {
            // Windows only lets administrators and developers make links to files.
            return;
        }
        for plan in [
            place.plan(&[("a", Some("old"), Some("new"))]),
            place.plan(&[("a", Some("old"), None)]),
        ] {
            let error = apply(&plan, &place.backups).unwrap_err();
            assert!(matches!(error, AgentError::Link(_)), "{error}");
        }
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    }

    /// Lets the work fail at every single moment and expects the old state each time.
    #[test]
    fn a_failure_at_any_moment_puts_everything_back() {
        let changes = [
            ("a", Some("old a"), Some("new a")),
            ("new/deep/b", None, Some("b")),
            ("c", Some("old c"), None),
            ("new/d", None, Some("d")),
            ("e", Some("old e"), Some("new e")),
        ];
        let mut moments = 0;
        for stop in 0.. {
            let place = Place::new();
            for (name, before, _) in changes {
                if let Some(before) = before {
                    fs::write(place.agent.join(name), before).unwrap();
                }
            }
            let before = place.agent_files();
            let mut count = 0;
            let result = run(&place.plan(&changes), &place.backups, &mut |_, _| {
                count += 1;
                if count > stop {
                    return Err(io::Error::other("test"));
                }
                Ok(())
            });
            if result.is_ok() {
                moments = count;
                break;
            }
            assert!(matches!(result, Err(AgentError::Io { .. })));
            assert_eq!(place.agent_files(), before, "stopped after {stop}");
        }
        // 3 copies, 2 folders and 4 moments for each of the 5 files.
        assert_eq!(moments, 3 + 2 + 4 * 5);
    }

    #[test]
    fn another_program_in_between_keeps_its_version() {
        for (moment, theirs, expected) in [
            (Moment::BeforeWriting, Some("theirs"), Some("theirs")),
            (Moment::BeforeReplacing, Some("theirs"), Some("theirs")),
            // By chance the same as ours would be. It is theirs all the same.
            (Moment::BeforeReplacing, Some("new"), Some("new")),
            (Moment::BeforeChecking, Some("theirs"), Some("theirs")),
            // The file vanished after we wrote it. Its old content is the best we can give back.
            (Moment::BeforeChecking, None, Some("old")),
        ] {
            let place = Place::new();
            let file = place.agent.join("b");
            fs::write(place.agent.join("a"), "old a").unwrap();
            fs::write(&file, "old").unwrap();
            let plan = place.plan(&[
                ("a", Some("old a"), Some("new a")),
                ("b", Some("old"), Some("new")),
            ]);
            let error = run(&plan, &place.backups, &mut |now, path| {
                if now == moment && path == file {
                    match theirs {
                        Some(text) => fs::write(path, text)?,
                        None => fs::remove_file(path)?,
                    }
                }
                Ok(())
            })
            .unwrap_err();
            assert!(matches!(error, AgentError::Changed(_)), "{error}");
            assert_eq!(fs::read(place.agent.join("a")).unwrap(), b"old a");
            assert_eq!(
                fs::read_to_string(&file).ok().as_deref(),
                expected,
                "{moment:?}"
            );
        }
    }

    #[test]
    fn says_where_the_copy_is_if_nothing_can_be_put_back() {
        let place = Place::new();
        let file = place.agent.join("a");
        fs::write(&file, "old").unwrap();
        let plan = place.plan(&[("a", Some("old"), Some("new"))]);
        let error = run(&plan, &place.backups, &mut |moment, path| {
            if moment == Moment::AfterChecking {
                // A folder in the place of the file makes every repair fail.
                fs::remove_file(path)?;
                fs::create_dir(path)?;
                return Err(io::Error::other("test"));
            }
            Ok(())
        })
        .unwrap_err();
        let copy = backup_file(&place.backups, &file);
        assert!(error.to_string().contains(&copy.display().to_string()));
        assert_eq!(fs::read(copy).unwrap(), b"old");
    }

    #[test]
    fn a_write_protected_file_is_refused() {
        let place = Place::new();
        let file = place.agent.join("a");
        fs::write(&file, "old").unwrap();
        let mut rights = fs::metadata(&file).unwrap().permissions();
        let writable = rights.clone();
        rights.set_readonly(true);
        fs::set_permissions(&file, rights).unwrap();
        let result = apply(
            &place.plan(&[("new", None, Some("x")), ("a", Some("old"), Some("new"))]),
            &place.backups,
        );
        fs::set_permissions(&file, writable).unwrap();
        // The administrator of a Unix system may write to every file.
        if cfg!(unix) && result.is_ok() {
            return;
        }
        assert!(matches!(result, Err(AgentError::Io { .. })));
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert!(!place.agent.join("new").exists());
    }

    #[test]
    fn empty_folders_of_ours_go_away() {
        let place = Place::new();
        for folder in ["a/b/c", "keep", "theirs"] {
            fs::create_dir_all(place.agent.join(folder)).unwrap();
        }
        fs::write(place.agent.join("keep/x"), "x").unwrap();
        fs::write(place.agent.join("a/b/c/x"), "x").unwrap();
        let outside = place.root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let mut plan = place.plan(&[("a/b/c/x", Some("x"), None)]);
        plan.cleanup = ["a", "a/b", "a/b/c", "keep", "missing", "../outside"]
            .map(|name| place.agent.join(name))
            .to_vec();
        plan.cleanup.push(outside.clone());
        apply(&plan, &place.backups).unwrap();
        assert!(!place.agent.join("a").exists());
        assert!(place.agent.join("keep/x").exists());
        assert!(place.agent.join("theirs").exists());
        assert!(outside.exists());
    }

    #[cfg(unix)]
    #[test]
    fn access_rights_stay_and_new_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        let place = Place::new();
        for (name, rights) in [("a", 0o600), ("b", 0o640), ("c", 0o755)] {
            let file = place.agent.join(name);
            fs::write(&file, "old").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(rights)).unwrap();
            let plan = place.plan(&[(name, Some("old"), Some("new"))]);
            run(&plan, &place.backups, &mut |moment, path| {
                if moment == Moment::BeforeReplacing {
                    for entry in fs::read_dir(path.parent().unwrap())? {
                        let entry = entry?;
                        if entry.file_name().to_string_lossy().ends_with(".tmp") {
                            assert_eq!(mode(&entry.path()) & !rights, 0);
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(mode(&file), rights);
            assert_eq!(mode(&backup_file(&place.backups, &file)), 0o600);
        }
        apply(&place.plan(&[("new/x", None, Some("x"))]), &place.backups).unwrap();
        assert_eq!(mode(&place.agent.join("new/x")), 0o600);
        assert_eq!(mode(&place.agent.join("new")), 0o700);
        assert_eq!(mode(&place.backups), 0o700);
    }

    #[cfg(windows)]
    fn access_rules(path: &Path) -> String {
        let output = std::process::Command::new("icacls")
            .arg(path)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// A file that only the person may read must not take over the wider rights of its folder.
    #[cfg(windows)]
    #[test]
    fn access_rules_stay() {
        let place = Place::new();
        let file = place.agent.join("a");
        fs::write(&file, "old").unwrap();
        let inherited = access_rules(&file);
        // Turns the inherited rules into own ones and takes the administrators out.
        for rule in [&["/inheritance:d"][..], &["/remove:g", "*S-1-5-32-544"]] {
            let done = std::process::Command::new("icacls")
                .arg(&file)
                .args(rule)
                .output()
                .unwrap();
            assert!(done.status.success());
        }
        let own = access_rules(&file);
        assert_ne!(own, inherited);
        apply(
            &place.plan(&[("a", Some("old"), Some("new"))]),
            &place.backups,
        )
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(access_rules(&file), own);

        // Also when the change is put back.
        let plan = place.plan(&[("a", Some("new"), Some("newer"))]);
        let result = run(&plan, &place.backups, &mut |moment, _| match moment {
            Moment::AfterChecking => Err(io::Error::other("test")),
            _ => Ok(()),
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(access_rules(&file), own);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_is_in_use_stops_everything() {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ: u32 = 1;
        let place = Place::new();
        let file = place.agent.join("b");
        fs::write(place.agent.join("a"), "old").unwrap();
        fs::write(&file, "old").unwrap();
        let plan = place.plan(&[
            ("a", Some("old"), Some("new")),
            ("b", Some("old"), Some("new")),
        ]);
        for share in [0, SHARE_READ] {
            let held = OpenOptions::new()
                .read(true)
                .share_mode(share)
                .open(&file)
                .unwrap();
            let error = apply(&plan, &place.backups).unwrap_err();
            assert!(matches!(error, AgentError::Io { .. }), "{error}");
            drop(held);
            assert_eq!(fs::read(place.agent.join("a")).unwrap(), b"old");
        }
        // The other program opens it only after the first file was written.
        let mut held = None;
        let error = run(&plan, &place.backups, &mut |moment, path| {
            if moment == Moment::BeforeReplacing && path == file {
                held = Some(
                    OpenOptions::new()
                        .read(true)
                        .share_mode(SHARE_READ)
                        .open(path)?,
                );
            }
            Ok(())
        })
        .unwrap_err();
        drop(held);
        assert!(matches!(error, AgentError::Io { .. }), "{error}");
        assert_eq!(fs::read(place.agent.join("a")).unwrap(), b"old");
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(fs::read_dir(&place.agent).unwrap().count(), 2);
    }
}
