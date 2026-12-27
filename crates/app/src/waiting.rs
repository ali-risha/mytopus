//! What waits for the person's OK, and versions that don't fit together.

use std::path::Path;

use mytopus_agents::connectors::secrets;
use mytopus_agents::{Tool, Transport};
use mytopus_core::items::{Waiting, Who, some_of};
use mytopus_core::op::Kind;
use serde::{Deserialize, Serialize};

use crate::Inner;
use crate::doubles::{self, Double};
use crate::error::{Answer, ApiError};
use crate::items::{VersionRequest, item_id, tool_text, version_id};
use crate::show::{By, FileDiff, MAX_LINES, ShownSource, kind_name, shown_text, where_to};

#[derive(Debug, Serialize)]
pub(crate) struct WaitingList {
    items: Vec<ShownWaiting>,
    choices: Vec<Choice>,
    doubles: Vec<Double>,
}

#[derive(Debug, Serialize)]
struct ShownWaiting {
    id: String,
    version: String,
    kind: &'static str,
    area: String,
    title: String,
    by: By,
    source: Option<ShownSource>,
    at: i64,
    is_new: bool,
    reasons: Vec<String>,
    text: String,
    diff: Vec<FileDiff>,
}

/// Something that was changed in two places at the same time.
#[derive(Debug, Serialize)]
struct Choice {
    id: String,
    kind: &'static str,
    area: String,
    title: String,
    versions: Vec<ShownVersion>,
}

#[derive(Debug, Serialize)]
struct ShownVersion {
    version: String,
    by: By,
    at: i64,
    text: String,
    diff: Vec<FileDiff>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApproveRequest {
    id: String,
    version: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChooseRequest {
    id: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

/// Endings of files that a computer runs, or that make it run something.
#[rustfmt::skip]
const PROGRAMS: [&str; 71] = [
    // Scripts
    "sh", "bash", "zsh", "fish", "ksh", "csh", "nu", "command", "awk", "tcl", "lua", "pl", "pm", "php", "py", "pyw",
    "pyz", "rb", "r", "js", "cjs", "mjs", "jsx", "ts", "cts", "mts", "tsx", "go", "swift", "java", "groovy", "kts",
    "ipynb", "applescript", "scpt", "ps1", "psm1", "bat", "cmd", "vbs", "vbe", "vb", "jse", "wsf", "wsh", "hta",
    // Programs and installers
    "exe", "com", "scr", "pif", "cpl", "msi", "msix", "appx", "dll", "so", "dylib", "jar", "appimage", "deb", "rpm",
    "pkg", "dmg", "app", "apk",
    // Shortcuts and settings that start something
    "lnk", "url", "desktop", "reg", "inf", "service",
];
/// Files without an ending that are only there to be read. Any other could be a program.
const TEXTS: [&str; 9] = [
    "authors",
    "changelog",
    "copying",
    "license",
    "licence",
    "notice",
    "readme",
    "todo",
    "version",
];

fn may_run(path: &str) -> bool {
    let path = Path::new(path);
    let lower = |part: Option<&std::ffi::OsStr>| {
        part.map(|p| p.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    // Windows ignores dots and spaces at the end.
    let name = lower(path.file_name());
    let name = Path::new(name.trim_end_matches(['.', ' ']));
    match name.extension() {
        Some(ending) => PROGRAMS.contains(&&*ending.to_string_lossy()),
        None => !TEXTS.contains(&&*name.to_string_lossy()),
    }
}

/// So many lines are in the whole list at most, however much somebody proposes.
const MAX_LIST: usize = 60_000;

/// What the person should know before they say yes, besides what looks odd.
fn consequences(waiting: &Waiting) -> Vec<String> {
    match waiting.kind {
        Kind::Tool => match serde_json::from_str::<Tool>(&waiting.body.text) {
            Ok(tool) => {
                let place = where_to(&tool);
                let mut list = vec![match tool.transport {
                    Transport::Stdio { .. } => {
                        format!("It starts this program on your computers: {place}")
                    }
                    Transport::Http { .. } => format!("It connects to {place}"),
                }];
                let logins = secrets::labels(&tool);
                let logins: Vec<&str> = logins.iter().map(String::as_str).collect();
                if !logins.is_empty() {
                    let logins = some_of(&logins);
                    list.push(format!("It asks you for a password or key: {logins}"));
                }
                list
            }
            Err(_) => vec!["Mytopus does not understand this connection.".into()],
        },
        Kind::Skill => {
            let files = waiting.body.files.keys().map(String::as_str);
            let programs: Vec<&str> = files.filter(|path| may_run(path)).collect();
            if programs.is_empty() {
                return Vec::new();
            }
            vec![format!(
                "It has programs in it that your agents may run: {}",
                some_of(&programs)
            )]
        }
        _ => Vec::new(),
    }
}

impl Inner {
    pub(crate) fn waiting_list(&self) -> Answer<WaitingList> {
        self.brain(|brain| {
            let show = brain.show();
            let mut room = MAX_LIST;
            let items = brain.store.waiting().into_iter().map(|w| {
                let mut reasons = consequences(&w);
                let mut left = room.min(MAX_LINES);
                room -= left;
                let now = w.now.as_deref();
                let (diff, too_long) = show.diff_within(w.kind, now, Some(&w.body), &mut left);
                room += left;
                if !too_long.is_empty() {
                    let names: Vec<&str> = too_long.iter().map(String::as_str).collect();
                    let names = some_of(&names);
                    reasons.push(format!("This is too long to be shown here: {names}"));
                }
                reasons.extend(brain.store.reasons(&w));
                ShownWaiting {
                    id: w.id.to_string(),
                    version: w.version.to_string(),
                    kind: kind_name(w.kind),
                    area: w.body.space.clone(),
                    title: w.body.name.clone(),
                    by: show.by(&w.body.by, &w.dev),
                    source: ShownSource::of_body(&w.body),
                    at: w.at,
                    is_new: w.now.is_none(),
                    reasons,
                    text: shown_text(w.kind, &w.body),
                    diff,
                }
            });
            let views = brain.store.views(&Who::Person).into_iter();
            let choices = views.filter(|v| !v.conflict.is_empty()).map(|view| {
                let versions = view.conflict.iter().filter_map(|op| {
                    let step = brain.store.step(&view.id, op)?;
                    let version = brain.store.state().items.get(&view.id)?.version(op)?;
                    let body = step.after?;
                    Some(ShownVersion {
                        version: op.to_string(),
                        by: show.by(&body.by, &version.dev),
                        at: version.at,
                        text: shown_text(view.kind, &body),
                        diff: show.diff(view.kind, step.before.as_deref(), Some(&body)),
                    })
                });
                Choice {
                    id: view.id.to_string(),
                    kind: kind_name(view.kind),
                    area: view.body.space.clone(),
                    title: view.body.name.clone(),
                    versions: versions.collect(),
                }
            });
            Ok(WaitingList {
                items: items.collect(),
                choices: choices.collect(),
                doubles: doubles::list(brain.store, &brain.config, &show),
            })
        })
    }

    pub(crate) fn waiting_approve(&self, request: ApproveRequest) -> Answer<()> {
        let (id, version) = (item_id(&request.id)?, version_id(&request.version)?);
        self.change(|brain| {
            let store = &mut *brain.store;
            let mut text = request.text;
            if let Some(waiting) = store
                .waiting()
                .into_iter()
                .find(|w| w.id == id && w.version == version)
            {
                text = match (waiting.kind, text) {
                    // The settings of an area are shown as a text, but they are not one.
                    (Kind::Space, _) => None,
                    (Kind::Tool, Some(text)) => Some(tool_text(&waiting.body.name, &text)?),
                    (_, text) => text,
                };
            }
            Ok(store.approve(&Who::Person, &id, &version, text)?)
        })
    }

    pub(crate) fn waiting_reject(&self, request: VersionRequest) -> Answer<()> {
        let (id, version) = (item_id(&request.id)?, version_id(&request.version)?);
        self.change(|brain| Ok(brain.store.reject(&Who::Person, &id, &version)?))
    }

    pub(crate) fn waiting_choose(&self, request: ChooseRequest) -> Answer<()> {
        let id = item_id(&request.id)?;
        let version = request.version.as_deref().map(version_id).transpose()?;
        if version.is_some() == request.text.is_some() {
            return Err(ApiError::invalid(
                "Choose one version, or write a new text.",
            ));
        }
        self.change(|brain| {
            let store = &mut *brain.store;
            let view = store.view(&Who::Person, &id);
            let text = match (view.map(|v| (v.kind, v.body)), request.text) {
                (Some((Kind::Tool, body)), Some(text)) => Some(tool_text(&body.name, &text)?),
                (_, text) => text,
            };
            Ok(store.choose(&Who::Person, &id, version.as_ref(), text)?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_a_computer_may_run() {
        for path in [
            "scripts/run.py",
            "run.PS1",
            "tool.cjs",
            "a/b/helper",
            "Makefile",
            "x.hta",
            "setup.lnk",
            "notes.txt.exe",
            "run.bat. ",
            ".command",
        ] {
            assert!(may_run(path), "{path}");
        }
        for path in [
            "LICENSE",
            "docs/readme",
            "table.csv",
            "notes.md",
            "a.sh/notes.txt",
        ] {
            assert!(!may_run(path), "{path}");
        }
    }
}
