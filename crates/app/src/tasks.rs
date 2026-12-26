//! The list of tasks that the person and the agents share.

use std::collections::BTreeSet;

use mytopus_core::items::{Draft, Who};
use mytopus_core::op::Kind;
use mytopus_core::tasks::{Task, TaskState, TaskUpdate};
use serde::{Deserialize, Serialize};

use crate::Inner;
use crate::error::{Answer, ApiError};
use crate::items::{NewId, item_id};
use crate::show::Show;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct ListRequest {
    area: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Tasks {
    tasks: Vec<ShownTask>,
    warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ShownTask {
    id: String,
    area: String,
    title: String,
    text: String,
    state: &'static str,
    agent_name: Option<String>,
    until: Option<i64>,
    branch: Option<String>,
    files: BTreeSet<String>,
    at: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveRequest {
    #[serde(default)]
    id: Option<String>,
    area: String,
    title: String,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SetRequest {
    id: String,
    state: String,
}

fn shown(show: &Show, task: Task) -> ShownTask {
    let body = &task.view.body;
    ShownTask {
        id: task.view.id.to_string(),
        area: body.space.clone(),
        title: body.name.clone(),
        text: body.text.clone(),
        state: task.state.as_str(),
        agent_name: task.claim.as_ref().map(|(agent, _)| show.agent(agent)),
        until: task.until,
        branch: task.branch.clone(),
        files: task.files.clone(),
        at: task.view.at,
    }
}

impl Inner {
    pub(crate) fn tasks_list(&self, request: ListRequest) -> Answer<Tasks> {
        self.brain(|brain| {
            let show = brain.show();
            let mut tasks = brain.store.tasks(&Who::Person);
            tasks.retain(|t| {
                request
                    .area
                    .as_ref()
                    .is_none_or(|a| *a == t.view.body.space)
            });
            Ok(Tasks {
                tasks: tasks.into_iter().map(|t| shown(&show, t)).collect(),
                warnings: brain.store.task_warnings(&Who::Person),
            })
        })
    }

    pub(crate) fn tasks_save(&self, request: SaveRequest) -> Answer<NewId> {
        let title = request.title.trim();
        if title.is_empty() {
            return Err(ApiError::invalid("The title is empty.").hint("Write a short title."));
        }
        let draft = Draft {
            item: request.id.as_deref().map(item_id).transpose()?,
            ..Draft::new(Kind::Task, &request.area, title, &request.text)
        };
        self.change(|brain| {
            let saved = brain.store.save(&Who::Person, draft)?;
            Ok(NewId {
                id: saved.id.to_string(),
            })
        })
    }

    pub(crate) fn tasks_set(&self, request: SetRequest) -> Answer<()> {
        let id = item_id(&request.id)?;
        let state = TaskState::parse(&request.state).filter(|s| *s != TaskState::Claimed);
        let state = state.ok_or_else(|| ApiError::invalid("A task can't be set to this."))?;
        self.change(|brain| {
            let update = TaskUpdate {
                state: Some(state),
                ..TaskUpdate::default()
            };
            brain.store.update_task(&Who::Person, &id, update)?;
            Ok(())
        })
    }
}
