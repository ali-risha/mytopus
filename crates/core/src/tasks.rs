//! Tasks that several agents can work on without getting in each other's way, and notes for
//! whoever continues the work.

use std::collections::{BTreeMap, BTreeSet};

use crate::ids::ItemId;
use crate::items::{BrainError, Draft, Saved, View, Who};
use crate::op::Kind;
use crate::store::Store;

/// An agent keeps a task for this long. Working on it renews the claim, so a crashed agent does
/// not block the task for others.
pub const CLAIM_MS: i64 = 30 * 60 * 1000;
/// Renew when less than this is left. Every renewal is a change in the log, so not too often.
const RENEW_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Open,
    Claimed,
    Done,
    Cancelled,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Claimed => "claimed",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Open, Self::Claimed, Self::Done, Self::Cancelled]
            .into_iter()
            .find(|s| s.as_str() == text)
    }
}

#[derive(Debug, Clone)]
pub struct Task {
    pub view: View,
    pub state: TaskState,
    /// Agent and chat that work on it.
    pub claim: Option<(String, String)>,
    pub until: Option<i64>,
    pub branch: Option<String>,
    /// Files the work touches, as the agent named them.
    pub files: BTreeSet<String>,
}

impl Task {
    fn from_view(view: View, now: i64) -> Self {
        let body = &view.body;
        let until = body
            .field("claimed-until")
            .and_then(|v| v.parse::<i64>().ok());
        let mut state = body
            .field("state")
            .and_then(TaskState::parse)
            .unwrap_or(TaskState::Open);
        if state == TaskState::Claimed && until.is_none_or(|u| u <= now) {
            state = TaskState::Open;
        }
        let claim = body
            .field("claimed-by")
            .filter(|_| state == TaskState::Claimed)
            .and_then(|v| v.split_once(' '))
            .map(|(agent, session)| (agent.to_owned(), session.to_owned()));
        let files = body.field("files").unwrap_or_default();
        Self {
            state,
            claim,
            until: until.filter(|_| state == TaskState::Claimed),
            branch: body.field("branch").map(str::to_owned),
            files: files
                .lines()
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(str::to_owned)
                .collect(),
            view,
        }
    }

    fn is_claimed_by(&self, who: &Who) -> bool {
        match (who, &self.claim) {
            (Who::Agent { id, session }, Some((agent, chat))) => id == agent && session == chat,
            _ => false,
        }
    }
}

/// What an agent wants to change about a task.
#[derive(Debug, Clone, Default)]
pub struct TaskUpdate {
    pub state: Option<TaskState>,
    pub branch: Option<String>,
    pub files: Option<BTreeSet<String>>,
    /// Added at the end of the description.
    pub note: Option<String>,
}

/// A note for whoever continues the work.
#[derive(Debug, Clone, Default)]
pub struct Handoff {
    pub goal: String,
    pub done: String,
    pub decisions: String,
    pub files: String,
    pub problems: String,
    pub next: String,
    pub branch: Option<String>,
}

impl Handoff {
    fn to_text(&self) -> String {
        [
            ("Goal", &self.goal),
            ("Done", &self.done),
            ("Decisions", &self.decisions),
            ("Files", &self.files),
            ("Open problems", &self.problems),
            ("Next step", &self.next),
        ]
        .iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(title, text)| format!("## {title}\n\n{}\n", text.trim()))
        .collect::<Vec<_>>()
        .join("\n")
    }
}

impl Store {
    /// All tasks this agent or person may see, newest first.
    pub fn tasks(&self, who: &Who) -> Vec<Task> {
        let now = self.now();
        self.views(who)
            .into_iter()
            .filter(|v| v.kind == Kind::Task)
            .map(|v| Task::from_view(v, now))
            .collect()
    }

    pub fn task(&self, who: &Who, id: &ItemId) -> Result<Task, BrainError> {
        self.view(who, id)
            .filter(|v| v.kind == Kind::Task)
            .map(|v| Task::from_view(v, self.now()))
            .ok_or(BrainError::NotFound)
    }

    /// Start working on a task. Fails if another agent works on it.
    pub fn claim_task(&mut self, who: &Who, id: &ItemId) -> Result<Task, BrainError> {
        let Who::Agent { id: agent, session } = who else {
            return Err(BrainError::Invalid(
                "Only an agent can start working on a task.".into(),
            ));
        };
        let owner = format!("{agent} {session}");
        // Another program may write between looking and saving. Then `heads` don't fit any more,
        // and the whole thing is tried again.
        for _ in 0..5 {
            self.refresh()?;
            let task = self.task(who, id)?;
            let mine = task.is_claimed_by(who);
            match task.state {
                TaskState::Claimed if !mine => return Err(taken(&task)),
                TaskState::Done | TaskState::Cancelled => {
                    return Err(BrainError::Invalid("This task is already closed.".into()));
                }
                _ => {}
            }
            let now = self.now();
            let since = task
                .view
                .body
                .field("claimed-at")
                .filter(|_| mine)
                .map_or_else(|| now.to_string(), str::to_owned);
            let fields = [
                ("state", TaskState::Claimed.as_str().to_owned()),
                ("claimed-by", owner.clone()),
                ("claimed-at", since),
                ("claimed-until", (now + CLAIM_MS).to_string()),
            ];
            let draft = Draft {
                fields: fields.map(|(k, v)| (k.to_owned(), Some(v))).into(),
                ..Draft::of(&task.view)
            };
            match self.save(who, draft) {
                Ok(_) => return self.task(who, id),
                Err(BrainError::Changed) => {}
                Err(e) => return Err(e),
            }
        }
        Err(BrainError::Changed)
    }

    /// Change a task. An agent can only change tasks that nobody else works on.
    pub fn update_task(
        &mut self,
        who: &Who,
        id: &ItemId,
        update: TaskUpdate,
    ) -> Result<Task, BrainError> {
        for _ in 0..5 {
            self.refresh()?;
            let task = self.task(who, id)?;
            let mine = task.is_claimed_by(who);
            if task.state == TaskState::Claimed && !mine && matches!(who, Who::Agent { .. }) {
                return Err(taken(&task));
            }
            let mut fields: BTreeMap<String, Option<String>> = BTreeMap::new();
            match update.state {
                Some(TaskState::Claimed) => return self.claim_task(who, id),
                Some(state) => {
                    fields.insert("state".into(), Some(state.as_str().into()));
                    for name in ["claimed-by", "claimed-at", "claimed-until"] {
                        fields.insert(name.into(), None);
                    }
                }
                None if mine => {
                    let until = self.now() + CLAIM_MS;
                    fields.insert("claimed-until".into(), Some(until.to_string()));
                }
                None => {}
            }
            if let Some(branch) = &update.branch {
                fields.insert(
                    "branch".into(),
                    Some(branch.clone()).filter(|b| !b.is_empty()),
                );
            }
            if let Some(files) = &update.files {
                let list = files.iter().cloned().collect::<Vec<_>>().join("\n");
                fields.insert("files".into(), Some(list).filter(|l| !l.is_empty()));
            }
            let mut draft = Draft {
                fields,
                ..Draft::of(&task.view)
            };
            if let Some(note) = update.note.as_deref().map(str::trim)
                && !note.is_empty()
            {
                draft.text = format!("{}\n\n{note}\n", draft.text.trim_end())
                    .trim_start()
                    .to_owned();
            }
            match self.save(who, draft) {
                Ok(_) => return self.task(who, id),
                Err(BrainError::Changed) => {}
                Err(e) => return Err(e),
            }
        }
        Err(BrainError::Changed)
    }

    /// Keep the tasks of an agent that is still working. Called with each of its requests.
    pub fn renew_claims(&mut self, who: &Who) -> Result<(), BrainError> {
        let now = self.now();
        let soon: Vec<ItemId> = self
            .tasks(who)
            .into_iter()
            .filter(|t| t.is_claimed_by(who) && t.until.is_some_and(|u| u - now < RENEW_MS))
            .map(|t| t.view.id)
            .collect();
        for id in soon {
            self.update_task(who, &id, TaskUpdate::default())?;
        }
        Ok(())
    }

    /// Plain sentences about active tasks that touch the same files.
    pub fn task_warnings(&self, who: &Who) -> Vec<String> {
        let mut active: Vec<Task> = self.tasks(who);
        active.retain(|t| t.state == TaskState::Claimed);
        let mut warnings = Vec::new();
        for (i, a) in active.iter().enumerate() {
            for b in &active[i + 1..] {
                if let Some(file) = a.files.intersection(&b.files).next() {
                    warnings.push(format!(
                        "“{}” and “{}” both change {file}.",
                        a.view.body.name, b.view.body.name
                    ));
                }
            }
        }
        warnings
    }

    /// Leave a note for whoever continues.
    pub fn hand_off(
        &mut self,
        who: &Who,
        space: &str,
        handoff: &Handoff,
    ) -> Result<Saved, BrainError> {
        let draft = Draft {
            fields: BTreeMap::from([("branch".to_owned(), handoff.branch.clone())]),
            ..Draft::new(Kind::Handoff, space, &handoff.goal, &handoff.to_text())
        };
        self.save(who, draft)
    }

    /// The newest note of an area.
    pub fn last_handoff(&self, who: &Who, space: &str) -> Option<View> {
        self.views(who)
            .into_iter()
            .find(|v| v.kind == Kind::Handoff && v.body.space == space)
    }
}

fn taken(task: &Task) -> BrainError {
    let agent = task
        .claim
        .as_ref()
        .map_or("another agent", |c| c.0.as_str());
    BrainError::Invalid(format!(
        "Another chat ({agent}) works on this task right now. Please take a different one."
    ))
}
