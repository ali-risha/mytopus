use crate::computer::*;

const ID: &str = "cursor";

const FILES: &Files = &[
    (
        ".cursor/mcp.json",
        r#"{
  "mcpServers": {
    /* mine */
    "calendar": { "url": "https://calendar.example/mcp" }
  }
}
"#,
    ),
    (
        ".cursor/hooks.json",
        r#"{
  "version": 1,
  "hooks": {
    "sessionStart": [ { "command": "date" } ],
    "stop": [{ "command": "beep" }]
  }
}
"#,
    ),
];

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (
                ".cursor/mcp.json",
                r#""https://calendar.example/mcp" }"#,
                r#",
    "maps": {
      "url": "https://maps.example/mcp",
      "headers": {
        "Accept-Language": "de"
      }
    },
    "mytopus": {
      "type": "stdio",
      "command": "PROGRAM",
      "args": ["mcp", "--agent", "cursor"]
    },
    "notes": {
      "type": "stdio",
      "command": "PROGRAM",
      "args": ["run-tool", "--agent", "cursor", "notes"]
    },
    "weather": {
      "type": "stdio",
      "command": "npx",
      "args": ["-y", "@example/weather"],
      "env": {
        "UNITS": "metric"
      }
    }"#,
            ),
            (
                ".cursor/hooks.json",
                r#"{ "command": "date" }"#,
                r#", {"command": "PROGRAM hook cursor session-start", "type": "command", "timeout": 30}"#,
            ),
        ],
        &[],
        &[
            (".cursor/mcp.json", "/* mine */", "// mine"),
            (
                ".cursor/hooks.json",
                "[{ \"command\": \"beep\" }]",
                "[\n{ \"command\": \"beep\" } ]",
            ),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    check_new(
        ID,
        &[(
            ".cursor/hooks.json",
            r#"{
  "version": 1,
  "hooks": {
    "sessionStart": [
      {
        "command": "PROGRAM hook cursor session-start",
        "type": "command",
        "timeout": 30
      }
    ]
  }
}
"#,
        )],
    );
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        ".cursor/mcp.json",
        &[b"{\"mcpServers\": [1]}", b"{\"mcpServers\""],
    );
    check_refused(
        ID,
        ".cursor/hooks.json",
        &[b"{\"version\": 1, \"hooks\": {\"sessionStart\": {}}}"],
    );
}

#[test]
fn finds_what_the_agent_knows() {
    let computer = Computer::with(FILES);
    // Many people have names with spaces, because the makers of tools suggest them.
    computer.edit(
        ".cursor/mcp.json",
        "    /* mine */\n",
        &format!(
            "    \"My Notes\": {{\"command\": \"npx\", \"args\": [\"notes\", \"--key={}\"]}},\n",
            login(2)
        ),
    );
    for (name, text) in [
        (".cursor/agents/tester.md", "Test."),
        (".cursor/skills/mine/SKILL.md", "---\nname: mine\n---\n"),
        // These are found with the agents that they belong to.
        (".claude/skills/other/SKILL.md", "---\nname: other\n---\n"),
        (".cursor/cli-config.json", &login(1)),
    ] {
        computer.write(name, text);
    }
    let found = [
        "skill mine: SKILL.md",
        r#"{"name":"My Notes","type":"stdio","command":"npx","args":["notes","--key=${secret:My Notes/key}"],"env":{}}"#,
        r#"{"name":"calendar","type":"http","url":"https://calendar.example/mcp","headers":{}}"#,
        "file agents/tester.md",
    ];
    check_found(computer, ID, &found);
}
