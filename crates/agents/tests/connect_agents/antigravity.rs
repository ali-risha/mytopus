use crate::computer::*;

const ID: &str = "antigravity";

const FILES: &Files = &[
    (
        ".gemini/config/mcp_config.json",
        r#"{
    // My tools
    "mcpServers": {
        "calendar": { "serverUrl": "https://calendar.example/mcp" }, // often used
    }
}
"#,
    ),
    (
        ".gemini/config/hooks.json",
        r#"{
    "lint": { "PostToolUse": [ { "type": "command", "command": "lint" } ] }
}"#,
    ),
    (".gemini/config/AGENTS.md", "Be brief.\nAlways."),
    (".gemini/GEMINI.md", "Be kind.\n"),
];

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (
                ".gemini/config/mcp_config.json",
                "// often used\n",
                r#"        "maps": {
            "serverUrl": "https://maps.example/mcp",
            "headers": {
                "Accept-Language": "de"
            }
        },
        "mytopus": {
            "command": "PROGRAM",
            "args": ["mcp", "--agent", "antigravity"]
        },
        "notes": {
            "command": "PROGRAM",
            "args": ["run-tool", "--agent", "antigravity", "notes"]
        },
        "weather": {
            "command": "npx",
            "args": ["-y", "@example/weather"],
            "env": {
                "UNITS": "metric"
            }
        },
"#,
            ),
            (
                ".gemini/config/hooks.json",
                r#""command": "lint" } ] }"#,
                r#",
    "mytopus": {
        "SessionStart": [
            {
                "type": "command",
                "command": "PROGRAM hook antigravity session-start",
                "timeout": 30
            }
        ]
    }"#,
            ),
            (
                ".gemini/config/AGENTS.md",
                "Always.",
                &["\n\n", PART].concat(),
            ),
        ],
        &[],
        &[
            (
                ".gemini/config/mcp_config.json",
                "// My tools",
                "/* My\n    tools */",
            ),
            (
                ".gemini/config/mcp_config.json",
                "calendar.example/mcp",
                "calendar.example",
            ),
            (
                ".gemini/config/hooks.json",
                "\"lint\": {",
                "\"beep\": {},\n    \"lint\": {",
            ),
            (".gemini/config/AGENTS.md", "Be brief", "Be very brief"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    check_new(
        ID,
        &[
            (".gemini/config/AGENTS.md", &[PART, "\n"].concat()),
            (
                ".gemini/config/hooks.json",
                r#"{
  "mytopus": {
    "SessionStart": [
      {
        "type": "command",
        "command": "PROGRAM hook antigravity session-start",
        "timeout": 30
      }
    ]
  }
}
"#,
            ),
        ],
    );
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        ".gemini/config/mcp_config.json",
        &[
            b"{\"mcpServers\": {\"mytopus\": {\"serverUrl\": \"https://x.example\"}}}",
            b"{'mcpServers': [}",
            b"3",
        ],
    );
    check_refused(
        ID,
        ".gemini/config/hooks.json",
        &[
            b"{\"mytopus\": []}",
            b"{\"mytopus\": {\"SessionStart\": 1}}",
        ],
    );
}

#[test]
fn finds_what_the_agent_knows() {
    let mut computer = Computer::with(FILES);
    computer.edit(
        ".gemini/config/mcp_config.json",
        "// often used",
        &format!(
            r#"
        "code": {{ "command": "code", "env": {{ "CODE": "{}" }}, "cwd": "/tmp" }},"#,
            login(1)
        ),
    );
    for (name, text) in [
        ("rules/always.md", "---\ntrigger: always_on\n---\nUse tabs."),
        ("rules/asked.md", "---\ntrigger: manual\n---\nUse spaces."),
        ("agents/helper.md", "Help."),
        ("agents/tester/agent.md", "Test."),
        ("agents/tester/notes.md", "Something else."),
        ("skills/mine/SKILL.md", "---\nname: mine\n---\n"),
    ] {
        computer.write(&format!(".gemini/config/{name}"), text);
    }
    computer.write(".gemini/oauth_creds.json", login(2));
    let found = [
        "instructions Be brief.\nAlways.",
        "instructions Be kind.",
        "instructions Use tabs.",
        "file rules/asked.md",
        "skill mine: SKILL.md",
        r#"{"name":"calendar","type":"http","url":"https://calendar.example/mcp","headers":{}}"#,
        r#"{"name":"code","type":"stdio","command":"code","args":[],"env":{"CODE":{"secret":"code/CODE"}}}"#,
        "file agents/helper.md",
        "file agents/tester/agent.md",
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
