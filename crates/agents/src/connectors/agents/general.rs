//! The folder `.agents`, which more and more agents read. It helps with those that have no table of
//! their own. The formats are described on <https://agents.md> and <https://agentskills.io>.

use super::super::agent::Agent;
use super::super::copies::{Folder, Skills};
use super::super::shared::Shared;
use super::super::text::Text;
use crate::Limits;

pub(super) static AGENT: Agent = Agent {
    id: "general",
    name: "Other agents",
    folder: Shared::root,
    limits: Limits {
        bytes: 8_000,
        lines: 120,
    },
    text: Some(Text {
        files: &["AGENTS.md"],
        largest: 32 * 1024,
        ..Text::SIMPLE
    }),
    skills: Some(Skills {
        folder: Folder::Shared,
        also: &[],
        deep: false,
        built_in: None,
    }),
    notes: &[
        "This is for agents that Mytopus does not know yet. It helps if the agent reads the folder \
         .agents in your home folder. The Mytopus tools have to be added in the agent itself.",
    ],
    ..Agent::EMPTY
};
