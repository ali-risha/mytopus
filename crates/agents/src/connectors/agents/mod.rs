//! One table per agent. `docs/add-an-agent.md` explains how to add one.

mod antigravity;
mod claude_code;
mod claude_desktop;
mod codex;
mod copilot;
mod cursor;
mod dsh;
mod general;
mod grok;
mod hermes;
mod opencode;

use super::agent::Agent;

/// All agents, in the order in which people see them.
pub(crate) const ALL: [&Agent; 11] = [
    &claude_code::AGENT,
    &claude_desktop::AGENT,
    &codex::AGENT,
    &cursor::AGENT,
    &grok::AGENT,
    &copilot::AGENT,
    &antigravity::AGENT,
    &opencode::AGENT,
    &hermes::AGENT,
    &dsh::AGENT,
    &general::AGENT,
];

pub(crate) fn by_id(id: &str) -> Option<&'static Agent> {
    ALL.into_iter().find(|agent| agent.id == id)
}

#[cfg(test)]
mod tests {
    use super::super::edit::Format;
    use super::super::folders::fits;
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_table_is_complete() {
        let ids: BTreeSet<&str> = ALL.iter().map(|agent| agent.id).collect();
        assert_eq!(ids.len(), ALL.len());
        for agent in ALL {
            let id = agent.id;
            assert!(!id.is_empty() && !agent.name.is_empty());
            assert!(id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
            assert_eq!(agent.text.is_some(), agent.limits.bytes > 0, "{id}");
            assert_eq!(agent.text.is_some(), agent.limits.lines > 0, "{id}");
            if let Some(text) = &agent.text {
                assert!(!text.files.is_empty(), "{id}");
                // The person's own text needs room, too.
                assert!(agent.limits.bytes * 2 <= text.largest, "{id}");
            }
            let is_toml = agent
                .hook
                .as_ref()
                .is_some_and(|h| h.format == Format::Toml);
            assert!(!is_toml, "{id}: nobody has tried a start note in TOML yet");
            for command in agent.commands {
                assert!(agent.extras.contains(command), "{id}: {command}");
            }
            for note in agent.notes {
                assert!(note.ends_with('.'), "{note}");
            }
        }
    }

    /// Files that run on their own, hold logins, or belong to one of the other layers can never
    /// come from another computer.
    #[test]
    fn dangerous_files_can_not_move() {
        for agent in ALL {
            let mut forbidden: Vec<&str> = vec![
                "settings.json",
                "settings.local.json",
                "config.toml",
                "config.yaml",
                "config.json",
                "cordis.patch.yml",
                "cordis.yml",
                "mcp.json",
                "mcp-config.json",
                "mcp_config.json",
                "opencode.json",
                "opencode.jsonc",
                "claude_desktop_config.json",
                "auth.json",
                "mcp_credentials.json",
                ".credentials.json",
                ".claude.json",
                ".env",
                "hooks.json",
                "hooks/x.json",
                "hooks/x.sh",
                "hooks/x.js",
                "plugins/x.js",
                "plugin/x.ts",
                "rules/default.rules",
                "skills/x/SKILL.md",
                "CLAUDE.md",
                "AGENTS.md",
                "SOUL.md",
            ];
            if let Some(hook) = &agent.hook {
                forbidden.push(hook.file);
            }
            for name in forbidden {
                for pattern in agent.movable() {
                    assert!(!fits(pattern, name), "{}: {pattern} {name}", agent.id);
                }
            }
        }
    }
}
