use crate::computer::*;

const ID: &str = "copilot";

const FILES: &Files = &[
    (
        ".copilot/mcp-config.json",
        r#"{"mcpServers": {"calendar": {"type": "http", "url": "https://calendar.example", "headers": {}, "tools": ["*"]}}}"#,
    ),
    (".copilot/copilot-instructions.md", "- Be brief.\n\n"),
    (
        ".copilot/hooks/mine.json",
        "{\"version\": 1, \"hooks\": {}}",
    ),
];

const START: &str = if cfg!(windows) {
    r#"{
  "version": 1,
  "hooks": {
    "sessionStart": [
      {
        "type": "command",
        "powershell": "PROGRAM hook copilot session-start",
        "timeoutSec": 30
      }
    ]
  }
}
"#
} else {
    r#"{
  "version": 1,
  "hooks": {
    "sessionStart": [
      {
        "type": "command",
        "bash": "PROGRAM hook copilot session-start",
        "timeoutSec": 30
      }
    ]
  }
}
"#
};

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (
                ".copilot/mcp-config.json",
                r#""tools": ["*"]}"#,
                concat!(
                    r#", "maps": {"type": "http", "url": "https://maps.example/mcp", "headers": {"Accept-Language": "de"}, "tools": ["*"]}"#,
                    r#", "mytopus": {"type": "local", "command": "PROGRAM", "args": ["mcp", "--agent", "copilot"], "tools": ["*"]}"#,
                    r#", "notes": {"type": "local", "command": "PROGRAM", "args": ["run-tool", "--agent", "copilot", "notes"], "tools": ["*"]}"#,
                    r#", "weather": {"type": "local", "command": "npx", "args": ["-y", "@example/weather"], "env": {"UNITS": "metric"}, "tools": ["*"]}"#,
                ),
            ),
            (
                ".copilot/copilot-instructions.md",
                "- Be brief.\n\n",
                &["\n", PART, "\n"].concat(),
            ),
        ],
        &[(".copilot/hooks/mytopus.json", START)],
        &[
            (
                ".copilot/mcp-config.json",
                "{\"mcpServers\"",
                "{\"other\": [],\n\"mcpServers\"",
            ),
            (".copilot/copilot-instructions.md", "", "- Be kind.\n"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    let part = [PART, "\n"].concat();
    check_new(
        ID,
        &[
            (".copilot/hooks/mytopus.json", START),
            (".copilot/copilot-instructions.md", &part),
        ],
    );
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        ".copilot/mcp-config.json",
        &[
            b"{\"mcpServers\": {\"mytopus\": {}}}",
            b"{\"mcpServers\": null}",
            b"\"text\"",
        ],
    );
    check_refused(
        ID,
        ".copilot/hooks/mytopus.json",
        &[b"{\"hooks\": {\"sessionStart\": \"x\"}}"],
    );
}

#[test]
fn finds_what_the_agent_knows() {
    let mut computer = Computer::with(FILES);
    for (name, text) in [
        (
            "instructions/all.instructions.md",
            "---\napplyTo: \"**\"\n---\nUse tabs.",
        ),
        (
            "instructions/web/css.instructions.md",
            "---\napplyTo: \"**/*.css\"\n---\nUse spaces.",
        ),
        ("instructions/readme.md", "Something else."),
        ("agents/tester.agent.md", "Test."),
        ("agents/readme.md", "Something else."),
        ("skills/mine/SKILL.md", "---\nname: mine\n---\n"),
        ("config.json", &login(1)),
        ("session-state/1/events.jsonl", "{}"),
    ] {
        computer.write(&format!(".copilot/{name}"), text);
    }
    let found = [
        "instructions - Be brief.",
        "instructions Use tabs.",
        "file instructions/web/css.instructions.md",
        "skill mine: SKILL.md",
        r#"{"name":"calendar","type":"http","url":"https://calendar.example","headers":{}}"#,
        "file agents/tester.agent.md",
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
