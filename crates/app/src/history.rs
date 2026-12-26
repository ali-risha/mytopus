//! The history of the brain folder as a normal Git repository, for everybody who wants to look
//! at it with another program. Mytopus itself does not need it: all versions are in the brain.

use std::collections::BTreeSet;

use mytopus_core::folder;
use mytopus_core::history::{History, Snapshot};
use mytopus_core::items::{Happened, What};
use mytopus_core::op::Kind;

use crate::config::Status;
use crate::error::{Answer, ApiError, Code};
use crate::show::{Show, kind_name};
use crate::{Brain, Inner};

/// The folder of the history, next to the brain and never in a cloud drive.
pub(crate) const FOLDER: &str = "history.git";
/// So many changes are described in one commit.
const MAX_LINES: usize = 50;

impl Inner {
    /// Add the current state of the brain to the history. If something was erased for good, on
    /// any computer, the history starts anew, because the erased text is in its older part.
    /// Returns whether that worked.
    pub(crate) fn record_history(&self, brain: &Brain) -> Answer<bool> {
        let old = Status::load(&self.places.home)?;
        let erased = brain.store.state().items.values();
        let erased = erased.filter(|item| item.forgotten).count();
        let mut changes = brain.store.happened();
        changes.retain(|c| c.at > old.history_until && !c.waiting && !c.rejected);
        changes.retain(|c| c.kind != Kind::Unknown);
        changes.sort_by_key(|c| c.at);
        let until = changes.last().map_or(old.history_until, |c| c.at);

        let (author, message) = describe(&brain.show(), &changes);
        let snapshot = Snapshot {
            files: folder::tree(brain.store),
            author,
            message,
            unix_time: brain.store.now() / 1000,
        };
        let result = History::open(&self.places.home.join(FOLDER)).and_then(|history| {
            if erased > old.history_erased {
                let message = "Everything until now. Older states are gone, because something was erased for good.";
                return history.rewrite([Snapshot {
                    author: "Mytopus".into(),
                    message: message.into(),
                    ..snapshot
                }]);
            }
            let Snapshot { files, author, message, unix_time } = &snapshot;
            history.record(files, author, message, *unix_time).map(|_| ())
        });
        let problem = result.err().map(|e| {
            let hint = "Your brain itself is not affected. Mytopus tries it again by itself.";
            ApiError::new(
                Code::Internal,
                format!("In the Git history of your brain, {e}."),
            )
            .hint(hint)
        });
        let is_done = problem.is_none();
        let mut new = old.clone();
        new.history_problem = problem;
        if is_done {
            (new.history_until, new.history_erased) = (until, erased);
        }
        if new != old {
            Status::change(&self.places.home, |status| {
                status.history_problem = new.history_problem;
                status.history_until = new.history_until;
                status.history_erased = new.history_erased;
            })?;
        }
        Ok(is_done)
    }
}

/// Who did it, and what happened. `changes` are in the order in which they were made.
fn describe(show: &Show, changes: &[Happened]) -> (String, String) {
    let who = |change: &Happened| match &change.by.agent {
        Some(agent) => show.agent(agent),
        None => "You".to_owned(),
    };
    let line = |change: &Happened| {
        let what = match change.what {
            What::Created => "adds",
            What::Changed => "changes",
            What::Deleted => "deletes",
        };
        let kind = kind_name(change.kind);
        format!("{} {what} the {kind} \"{}\"", who(change), change.name)
    };
    let authors: BTreeSet<String> = changes.iter().map(who).collect();
    let author = match (authors.first(), authors.len()) {
        (Some(author), 1) => author.clone(),
        _ => "Mytopus".into(),
    };
    let lines: Vec<String> = changes.iter().map(line).collect();
    let message = match lines.as_slice() {
        [] => "Changes from another computer".into(),
        [line] => line.clone(),
        lines => {
            let first = lines.iter().take(MAX_LINES);
            let list: Vec<String> = first.map(|line| format!("- {line}")).collect();
            let more = lines.len().saturating_sub(MAX_LINES);
            let more = (more > 0)
                .then(|| format!("\n- and {more} more"))
                .unwrap_or_default();
            format!("{} changes\n\n{}{more}", lines.len(), list.join("\n"))
        }
    };
    (author, message)
}
