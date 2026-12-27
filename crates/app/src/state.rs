//! How Mytopus is doing, and its settings.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use mytopus_agents::Os;
use mytopus_core::ids::DeviceId;
use mytopus_core::membership::Membership;
use serde::{Deserialize, Serialize};

use crate::brain::{Closed, shut_out};
use crate::computers::Doer;
use crate::config::{Alarm, Config, KnownKeys, Mode, Status, Sync, Theme};
use crate::error::{Answer, ApiError, FULL};
use crate::kit::day;
use crate::place::label;
use crate::{Inner, doubles, hold};

/// The ids of the notices about damaged settings, about contents that are nowhere to be found, and
/// about files that need a key which this computer does not have.
const SETTINGS: &str = "settings";
const LOST: &str = "lost";
const LOCKED: &str = "no-key";
/// How the ids of notices about a new or a removed computer and a new recovery kit begin.
const COMPUTER: &str = "computer:";
const REMOVED: &str = "removed:";
const KIT: &str = "kit:";
/// More of the same than this is only counted: problems with files, or news about computers.
const MAX_SAME: usize = 5;
/// From this many percent on, the person hears how full the brain is.
const NEARLY_FULL: usize = 80;

#[derive(Debug, Serialize)]
pub(crate) struct State {
    version: &'static str,
    os: &'static str,
    phase: &'static str,
    /// Who has shut out this computer, if somebody has. Each of them only once.
    removed_by: Vec<Doer>,
    revision: u64,
    computer: Option<Computer>,
    /// The brain can be used, but the person may set up this computer again: it exists twice, or it
    /// can't read the newest changes any more.
    again: bool,
    waiting: usize,
    kit_saved: bool,
    copy: CopyState,
    notices: Vec<Notice>,
}

#[derive(Debug, Serialize)]
struct Computer {
    id: String,
    name: String,
}

#[derive(Debug, Serialize)]
struct CopyState {
    on: bool,
    label: Option<String>,
    last: Option<i64>,
    busy: bool,
    problem: Option<ApiError>,
}

#[derive(Debug, Serialize)]
struct Notice {
    id: String,
    level: &'static str,
    message: String,
    hint: Option<String>,
    /// It stays until the person says that they have seen it.
    can_close: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CloseRequest {
    id: String,
}

/// What the screens saw last. When something is different, the number rises.
#[derive(Default)]
pub(crate) struct Seen {
    mark: String,
    revision: u64,
}

#[derive(Debug, Serialize)]
pub(crate) struct Settings {
    theme: Theme,
    language: String,
    approve_on_each_computer: bool,
    sync: Sync,
    brain_folder: String,
    data_folder: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct SettingsRequest {
    theme: Option<Theme>,
    language: Option<String>,
    approve_on_each_computer: Option<bool>,
    sync: SyncRequest,
}

/// Kinds that are not named stay as they are.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SyncRequest {
    facts: Option<Mode>,
    rules: Option<Mode>,
    skills: Option<Mode>,
    added_skills: Option<Mode>,
    commands: Option<Mode>,
    tools: Option<Mode>,
    extras: Option<Mode>,
    projects: Option<Mode>,
}

fn notice(id: &str, level: &'static str, message: String, hint: Option<&str>) -> Notice {
    Notice {
        id: id.into(),
        level,
        message,
        hint: hint.map(Into::into),
        can_close: false,
    }
}

fn from_problem(id: &str, level: &'static str, problem: &ApiError) -> Notice {
    notice(id, level, problem.message.clone(), problem.hint.as_deref())
}

/// Time and size of a file, to see whether it was changed.
fn stamp(path: &Path) -> String {
    fs::metadata(path).map_or_else(
        |_| "none".into(),
        |found| format!("{:?} {}", found.modified().ok(), found.len()),
    )
}

/// Who has shut out a computer, and when. Each of them only once.
fn doers_against(membership: &Membership, id: &DeviceId) -> Vec<Doer> {
    let mut seen = BTreeSet::new();
    let reasons = membership.members.get(id).into_iter().flat_map(|m| &m.out);
    let first = reasons.filter(|reason| seen.insert(&reason.by.by));
    let doers = first.map(|reason| Doer::of(membership, &reason.by));
    doers.take(MAX_SAME).collect()
}

/// How a sentence names somebody who has done something.
fn whom(doer: &Doer) -> String {
    match &doer.name {
        Some(name) => format!("“{name}”"),
        None => "the recovery kit".into(),
    }
}

/// What the person has to do if it was not them. Whoever can still write into the storage could
/// shut out everybody else as soon as they hear of it, so its password comes first.
fn if_not_you(doer: &Doer, then: &str) -> String {
    match &doer.name {
        Some(name) => format!(
            "If that was not you, somebody else may be using “{name}”. First change the password of \
             your storage. Then remove “{name}” in the list of computers{then}."
        ),
        None => format!(
            "If that was not you, somebody else has your recovery kit. First change the password of \
             your storage. Then make a new kit{then}."
        ),
    }
}

fn can_close(id: String, message: String, hint: &str) -> Notice {
    Notice {
        can_close: true,
        ..notice(&id, "warn", message, Some(hint))
    }
}

/// Only the first ones of a list, and how many there are besides.
fn only_some(mut list: Vec<Notice>, id: &str, what: &str) -> Vec<Notice> {
    let more = list.len().saturating_sub(MAX_SAME);
    list.truncate(MAX_SAME);
    if more > 0 {
        let hint = "Look at the list of computers.";
        list.push(notice(id, "warn", format!("{more} {what}"), Some(hint)));
    }
    list
}

/// Everybody who can open the brain now and could not before, as far as the person knows.
fn newcomers(known: &KnownKeys, now: &Membership) -> Vec<Notice> {
    let new = now.active().filter(|(id, _)| !known.computers.contains(id));
    let new = new.map(|(id, member)| {
        let (name, doer) = (&member.name, Doer::of(now, &member.added));
        let id = format!("{COMPUTER}{id}");
        if member.added.change.is_none() {
            // The first computer of the brain was removed, and does not count as removed any more.
            let message = format!("“{name}” is in your brain again, and can read all of it.");
            let hint = "If you don't have this computer any more, remove it in the list of \
                        computers.";
            return can_close(id, message, hint);
        }
        let message = format!(
            "“{name}” was added to your brain on {} by {}, and can read all of it.",
            day(doer.at),
            whom(&doer)
        );
        let then = match &doer.name {
            Some(_) => format!(", also remove “{name}”, and make a new recovery kit"),
            None => format!(" and remove “{name}” in the list of computers"),
        };
        can_close(id, message, &if_not_you(&doer, &then))
    });
    let what = "more computers were added to your brain, and can read all of it.";
    only_some(new.collect(), "computers", what)
}

/// Computers that could open the brain before, as far as the person knows, and can't any more.
fn removed_ones(known: &KnownKeys, now: &Membership) -> Vec<Notice> {
    let known = known.computers.iter();
    let gone = known.filter_map(|id| Some((id, now.members.get(id)?)));
    let gone = gone.filter(|(id, _)| now.is_out(id) && !now.is_contested(id));
    let gone = gone.filter_map(|(id, member)| {
        let (name, doer) = (&member.name, Doer::of(now, &member.out.first()?.by));
        let message = format!(
            "“{name}” was removed from your brain on {} by {}.",
            day(doer.at),
            whom(&doer)
        );
        let then = match &doer.name {
            Some(_) => {
                format!(", say there that you still have “{name}”, and make a new recovery kit")
            }
            None => format!(" and add “{name}” again"),
        };
        let hint = if_not_you(&doer, &then);
        Some(can_close(format!("{REMOVED}{id}"), message, &hint))
    });
    let what = "more computers were removed from your brain.";
    only_some(gone.collect(), "removed", what)
}

/// Computers about which only the person can decide.
fn contested_ones(known: &KnownKeys, now: &Membership) -> Option<Notice> {
    let members = now.members.iter();
    let mut names: Vec<(bool, &str)> = members
        .filter(|(id, _)| now.is_contested(id))
        .map(|(id, member)| (!known.computers.contains(id), member.name.as_str()))
        .collect();
    names.sort_by_key(|(is_unknown, _)| *is_unknown);
    let count = names.len();
    let mut named: Vec<String> = names
        .iter()
        .take(MAX_SAME)
        .map(|(_, name)| format!("“{name}”"))
        .collect();
    if count > named.len() {
        named.push(format!("{} more", count - named.len()));
    }
    let last = named.pop()?;
    let (who, verb) = match named.is_empty() {
        true => (last, "is"),
        false => (format!("{} and {last}", named.join(", ")), "are"),
    };
    Some(notice(
        "contested",
        "warn",
        format!("{who} {verb} shut out until you decide."),
        Some(
            "A computer that removed another one was removed itself, and Mytopus can't tell which \
             of them is still yours. Open the list of computers, remove the one that you don't have \
             any more, and say there which ones you still have. Until then, your agents don't get \
             what one of them has changed.",
        ),
    ))
}

/// Recovery kits that the person has not heard of here.
fn new_kits(known: &KnownKeys, now: &Membership) -> Vec<Notice> {
    if now.valid_kits().next().is_none() {
        let message = "At the moment, no recovery kit can open your brain.";
        let hint = "Make a new one on the page with your computers. Without it, nobody can get your \
                    brain back if all your computers are lost.";
        return vec![notice("no-kit", "warn", message.into(), Some(hint))];
    }
    let new = now.valid_kits().filter(|(id, _)| !known.kits.contains(id));
    let new = new.map(|(id, kit)| {
        let doer = Doer::of(now, &kit.made);
        let id = format!("{KIT}{id}");
        if kit.made.change.is_none() {
            let message = "The first recovery kit of your brain is valid again.".into();
            let hint = "The one that had replaced it can't open your brain. If you don't have the \
                        first one any more, make a new one.";
            return can_close(id, message, hint);
        }
        let message = format!(
            "The recovery kit that was made on {} by {} can open your brain. Kits that it replaced \
             don't work any more.",
            day(doer.at),
            whom(&doer)
        );
        let then = " and make a new recovery kit here";
        can_close(id, message, &if_not_you(&doer, then))
    });
    let what = "more recovery kits can open your brain.";
    only_some(new.collect(), "kits", what)
}

/// What the person has not heard of here about who can open the brain.
fn who_can_open(known: &KnownKeys, now: &Membership) -> Vec<Notice> {
    let mut list: Vec<Notice> = contested_ones(known, now).into_iter().collect();
    list.extend(newcomers(known, now));
    list.extend(removed_ones(known, now));
    list.extend(new_kits(known, now));
    list
}

/// Everything the person should know, the worst first.
fn notices(config: &Config, status: &Status, agent_name: impl Fn(&str) -> String) -> Vec<Notice> {
    let mut list = Vec::new();
    for alarm in &status.alarms {
        let (level, message, hint) = match alarm {
            Alarm::Twice(name) => (
                "problem",
                format!("The computer “{name}” seems to exist twice."),
                "This happens when its files were copied to another computer, or came back from a \
                 backup. After a backup, everything is fine. If you don't know the reason, somebody \
                 else may have its key. Then open Mytopus on another one of your computers, remove \
                 this one there, and add it again.",
            ),
            Alarm::Refused => (
                "warn",
                "Somebody put changes into the storage that are not from your computers. Mytopus \
                 ignored them."
                    .into(),
                "If you share this storage with somebody, change its password.",
            ),
            Alarm::Withdrawn(name) => (
                "warn",
                format!(
                    "“{name}” was let in, but adding it was stopped before it was complete. It is \
                     shut out again."
                ),
                "If you still want to add it, start again with a new code. If the numbers on the \
                 two computers were not the same, somebody else could have seen your memory. Then \
                 change the password of your storage.",
            ),
        };
        list.push(Notice {
            can_close: true,
            ..notice(&alarm.id(), level, message, Some(hint))
        });
    }
    // Without the storage, nobody has looked.
    if status.copy_problem.is_none() && status.locked.is_news(status.copy_tried) {
        list.push(Notice {
            can_close: true,
            ..from_problem(LOCKED, "problem", &ApiError::locked_out())
        });
    }
    if config.was_reset {
        list.push(Notice {
            can_close: true,
            ..notice(
                SETTINGS,
                "problem",
                "The settings of Mytopus on this computer were damaged, so they start from the \
                 beginning again. Your brain is not affected."
                    .into(),
                Some(
                    "Choose the place for the encrypted copy again, and connect your agents \
                     again. If you want to approve things on each computer, switch that on again.",
                ),
            )
        });
    }
    for part in &status.broken {
        let doing = part.doing();
        list.push(notice(
            &format!("broken:{doing}"),
            "problem",
            format!(
                "Mytopus made a mistake while {doing}. Everything else goes on, and it tries this \
                 again by itself."
            ),
            Some("If this message stays, please report it to the makers of Mytopus."),
        ));
    }
    if let Some(problem) = &status.folder_problem {
        list.push(from_problem("folder", "problem", problem));
    }
    for file in status.files.iter().take(MAX_SAME) {
        let place = if file.path.is_empty() {
            "The brain folder".to_owned()
        } else {
            file.path.clone()
        };
        let message = format!("{place}: {}", file.message);
        list.push(notice(
            &format!("file:{}", file.path),
            "warn",
            message,
            None,
        ));
    }
    if status.files.len() > MAX_SAME {
        let more = status.files.len() - MAX_SAME;
        let message = format!("{more} more files in the brain folder need your attention.");
        list.push(notice("files", "warn", message, None));
    }

    for (id, problem) in &status.agents {
        let mut one = from_problem(&format!("agent:{id}"), "warn", problem);
        one.message = format!("{}: {}", agent_name(id), one.message);
        list.push(one);
    }
    for (id, problem) in &status.chats {
        let mut one = from_problem(&format!("chats:{id}"), "info", problem);
        one.message = format!("Chats of {}: {}", agent_name(id), one.message);
        list.push(one);
    }
    if let Some(problem) = &status.history_problem {
        list.push(from_problem("history", "warn", problem));
    }
    let looked = status.copied.unwrap_or_default();
    if status.missing.is_empty() && status.lost.is_news(looked) {
        let message = match status.lost.count {
            1 => "A text or file of your memory is missing on this computer, and it is not in the \
                  encrypted copy either."
                .into(),
            count => format!(
                "{count} texts or files of your memory are missing on this computer, and they are \
                 not in the encrypted copy either."
            ),
        };
        list.push(Notice {
            can_close: true,
            ..notice(
                LOST,
                "warn",
                message,
                Some(
                    "Open Mytopus on your other computers. What one of them still has comes back \
                     by itself.",
                ),
            )
        });
    }
    if !status.missing.is_empty() {
        list.push(notice(
            "missing",
            "info",
            format!(
                "Some changes from {} are still on their way.",
                status.missing.join(", ")
            ),
            Some("A cloud drive can take a while. Mytopus looks again by itself."),
        ));
    }
    list
}

impl Inner {
    pub(crate) fn state(&self) -> Answer<State> {
        let home = &self.places.home;
        let os = match self.places.machine.os {
            Os::Windows => "windows",
            Os::Mac => "mac",
            Os::Linux => "linux",
        };
        let mut state = State {
            version: env!("CARGO_PKG_VERSION"),
            os,
            phase: "ready",
            removed_by: Vec::new(),
            revision: 0,
            computer: None,
            again: false,
            waiting: 0,
            kit_saved: false,
            copy: CopyState {
                on: false,
                label: None,
                last: None,
                busy: false,
                problem: None,
            },
            notices: Vec::new(),
        };
        let mut mark = String::new();
        let mut access = hold(&self.brain);
        let closed = match access.open() {
            Ok((opened, config)) => {
                let store = &opened.store;
                let status = Status::load(home)?;
                let me: &DeviceId = store.me();
                let members = &store.state().membership.members;
                state.computer = members.get(me).map(|m| Computer {
                    id: me.to_string(),
                    name: m.name.clone(),
                });
                state.again = status.may_set_up_again();
                state.waiting = store.open_decisions() + doubles::count(store, &config);
                state.kit_saved = config.kit_saved;
                state.copy = CopyState {
                    on: config.place.is_some(),
                    label: config
                        .place
                        .as_ref()
                        .map(|p| label(p, &self.places.machine)),
                    last: status.copied,
                    busy: config.place.is_some() && self.signal.is_copying(status.copy_tried),
                    problem: status.copy_problem.clone(),
                };
                let name = |id: &str| self.known.name(&config, id);
                let membership = &store.state().membership;
                state.notices = match &config.known_keys {
                    Some(known) => {
                        // The person is looking at this one right now.
                        let guest = self.present_guest();
                        let guest = guest.map(|id| format!("{COMPUTER}{id}"));
                        let mut list = who_can_open(known, membership);
                        list.retain(|notice| Some(&notice.id) != guest.as_ref());
                        list
                    }
                    // The settings were damaged, and nobody knows any more what was in them.
                    None => {
                        let all = Some(KnownKeys::all_of(membership));
                        Config::change(home, |config| config.known_keys = all)?;
                        Vec::new()
                    }
                };
                state.notices.extend(notices(&config, &status, name));
                if store.state().newer {
                    state.notices.push(notice(
                        "newer",
                        "warn",
                        "Some changes were made with a newer Mytopus. This one can't show them."
                            .into(),
                        Some("Please update Mytopus on this computer."),
                    ));
                }
                let used = store.used();
                if store.is_full() {
                    state.notices.push(notice(
                        "full",
                        "warn",
                        "Your brain is full. Your computers can't exchange anything any more."
                            .into(),
                        Some(FULL),
                    ));
                } else if used >= NEARLY_FULL {
                    state.notices.push(notice(
                        "full",
                        "warn",
                        format!(
                            "Your brain has used {used} percent of the changes that Mytopus can \
                             work with. When it is full, your computers can't exchange anything \
                             any more."
                        ),
                        Some(
                            "Normal use takes many years to get there. If this comes as a surprise, \
                             somebody else may be filling it. Then change the password of your \
                             storage, and look at the list of computers.",
                        ),
                    ));
                }
                // Times that change every minute are not worth loading everything again.
                let quiet = Status {
                    copied: None,
                    copy_tried: 0,
                    chats_seen: 0,
                    ..status
                };
                let _ = write!(mark, "{:?} {config:?} {quiet:?}", store.heights());
                let _ = write!(mark, "{}", stamp(&home.join("vault/chats/index.age")));
                let _ = write!(mark, "{}", stamp(&home.join("connections")));
                state.removed_by = doers_against(membership, me);
                shut_out(store)
            }
            Err(Closed::New) => {
                state.phase = "new";
                None
            }
            Err(Closed::Locked(e)) => Some(("locked", e)),
            Err(Closed::Newer(e)) => Some(("newer", e)),
            Err(Closed::Damaged(e)) => Some(("damaged", e)),
            Err(Closed::Broken(e)) => return Err(e),
        };
        drop(access);
        if let Some((phase, problem)) = closed {
            state.phase = phase;
            state.computer = None;
            state.again = false;
            state.notices = vec![from_problem(phase, "problem", &problem)];
        }
        let _ = write!(mark, "{}", state.phase);
        let mut seen = hold(&self.seen);
        if seen.mark != mark {
            seen.mark = mark;
            seen.revision += 1;
        }
        state.revision = seen.revision;
        Ok(state)
    }

    /// The person has seen a notice. It comes back if it happens again.
    pub(crate) fn notices_close(&self, request: CloseRequest) -> Answer<()> {
        let home = &self.places.home;
        let id_after = |start| request.id.strip_prefix(start).and_then(DeviceId::parse);
        let kit = id_after(KIT);
        let now = kit.is_some().then(|| {
            self.with_any(&mut hold(&self.brain), |brain| {
                Ok(KnownKeys::all_of(&brain.store.state().membership))
            })
        });
        let now = now.transpose()?;
        Config::change(home, |config| {
            if request.id == SETTINGS {
                config.was_reset = false;
            }
            let Some(known) = &mut config.known_keys else {
                return;
            };
            known.computers.extend(id_after(COMPUTER));
            if let Some(id) = id_after(REMOVED) {
                known.computers.remove(&id);
            }
            if let Some(now) = now {
                // If a kit is valid again that was replaced, the person has to hear of it.
                known.kits.extend(kit);
                known.kits.retain(|kit| now.kits.contains(kit));
            }
        })?;
        Status::change(home, |status| {
            status.alarms.retain(|alarm| alarm.id() != request.id);
            for (id, late) in [(LOST, &mut status.lost), (LOCKED, &mut status.locked)] {
                if request.id == id {
                    late.known = late.count;
                }
            }
        })
    }

    pub(crate) fn settings_get(&self) -> Answer<Settings> {
        let config = Config::load(&self.places.home)?;
        Ok(Settings {
            theme: config.theme,
            language: config.language,
            approve_on_each_computer: config.approve_on_each_computer,
            sync: config.sync,
            brain_folder: self.places.brain.display().to_string(),
            data_folder: self.places.home.display().to_string(),
        })
    }

    pub(crate) fn settings_set(&self, request: SettingsRequest) -> Answer<()> {
        let is_language = |l: &String| {
            !l.is_empty()
                && l.len() <= 20
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        if request.language.as_ref().is_some_and(|l| !is_language(l)) {
            return Err(ApiError::invalid("This is not a language."));
        }
        Config::change(&self.places.home, |config| {
            config.theme = request.theme.unwrap_or(config.theme);
            if let Some(language) = request.language {
                config.language = language;
            }
            if let Some(strict) = request.approve_on_each_computer {
                config.approve_on_each_computer = strict;
            }
            let (now, new) = (&mut config.sync, request.sync);
            for (now, new) in [
                (&mut now.facts, new.facts),
                (&mut now.rules, new.rules),
                (&mut now.skills, new.skills),
                (&mut now.added_skills, new.added_skills),
                (&mut now.commands, new.commands),
                (&mut now.tools, new.tools),
                (&mut now.extras, new.extras),
                (&mut now.projects, new.projects),
            ] {
                *now = new.unwrap_or(*now);
            }
        })?;
        self.signal.changed();
        Ok(())
    }
}
