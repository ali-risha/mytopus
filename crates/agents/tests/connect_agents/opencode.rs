use crate::computer::*;

const ID: &str = "opencode";
const TEXT: &str = ".config/opencode/AGENTS.md";

const FILES: &Files = &[
    (
        ".config/opencode/opencode.jsonc",
        r#"{
  "$schema": "https://opencode.ai/config.json",
  // My tools
  "mcp": {
    "calendar": {
      "type": "local",
      "command": ["npx", "-y", "@example/calendar"], // often used
    },
  },
}
"#,
    ),
    (TEXT, "Be brief.\n"),
];

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (
                ".config/opencode/opencode.jsonc",
                "// often used\n    },\n",
                r#"    "maps": {
      "type": "remote",
      "url": "https://maps.example/mcp",
      "headers": {
        "Accept-Language": "de"
      }
    },
    "mytopus": {
      "type": "local",
      "command": ["PROGRAM", "mcp", "--agent", "opencode"]
    },
    "notes": {
      "type": "local",
      "command": ["PROGRAM", "run-tool", "--agent", "opencode", "notes"]
    },
    "weather": {
      "type": "local",
      "command": ["npx", "-y", "@example/weather"],
      "environment": {
        "UNITS": "metric"
      }
    },
"#,
            ),
            (TEXT, "Be brief.\n", &["\n", PART, "\n"].concat()),
        ],
        &[],
        &[
            (
                ".config/opencode/opencode.jsonc",
                "  // My tools\n",
                "  \"theme\": \"night\", // My colors\n",
            ),
            (TEXT, "Be brief", "Be kind"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    check_new(ID, &[(TEXT, &[PART, "\n"].concat())]);
    let mut computer = Computer::new();
    computer.connect(ID, &wanted());
    assert!(computer.has(".config/opencode/opencode.json"));
    assert!(!computer.has(".config/opencode/opencode.jsonc"));
}

#[test]
fn unknown_formats_are_refused() {
    for name in ["opencode.json", "opencode.jsonc"] {
        check_refused(
            ID,
            &format!(".config/opencode/{name}"),
            &[
                b"{\"mcp\": true}",
                b"{\"mcp\": {\"mytopus\": {\"type\": \"remote\", \"url\": \"https://x.example\"}}}",
                b"{} // a\n}",
            ],
        );
    }
}

/// OpenCode reads both of its settings files.
#[test]
fn our_entries_stay_in_one_file() {
    let (first, second) = (
        ".config/opencode/opencode.json",
        ".config/opencode/opencode.jsonc",
    );
    let mut computer = Computer::with(FILES);
    computer.connect(ID, &wanted());
    computer.write(first, "{}");
    computer.connect(ID, &wanted_later());
    assert_eq!(computer.read(first), "{}");
    assert!(computer.read(second).contains("uvx"));
    computer.disconnect(ID);
    assert_eq!(computer.read(first), "{}");
    assert_eq!(computer.read(second), FILES[0].1);
}

/// Without a file of its own, OpenCode uses the instructions for Claude Code.
#[test]
fn other_instructions_are_not_hidden() {
    let mut computer = Computer::with(&[(".claude/CLAUDE.md", "Be brief.")]);
    let notes = computer.connect(ID, &wanted());
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("A file of its own would hide them"));
    assert!(!computer.has(TEXT));
    computer.disconnect(ID);

    // Our own file goes away again when the other one appears.
    let mut computer = Computer::new();
    computer.connect(ID, &wanted());
    assert!(computer.has(TEXT));
    computer.write(".claude/CLAUDE.md", "Be brief.");
    computer.connect(ID, &wanted());
    assert!(!computer.has(TEXT));
    // The person wants it anyway.
    computer.write(TEXT, "Be kind.");
    computer.connect(ID, &wanted());
    assert!(computer.read(TEXT).contains(PART));
    computer.disconnect(ID);
    assert_eq!(computer.read(TEXT), "Be kind.");
}

#[test]
fn finds_what_the_agent_knows() {
    let mut computer = Computer::with(FILES);
    computer.write(
        ".config/opencode/opencode.json",
        format!(
            r#"{{"mcp": {{
                "calendar": {{"type": "local", "command": ["npx", "-y", "@example/calendar"]}},
                "code": {{"type": "local", "command": ["npx", "code", "--key={}"], "environment": {{"HOME_ID": "7", "LOGIN": "{{env:CODE_LOGIN}}"}}, "enabled": true}},
                "off": {{"type": "local", "command": ["npx"], "enabled": false}}
            }}, "provider": {{"x": {{"options": {{"apiKey": "{}"}}}}}}}}"#,
            login(1),
            login(2)
        ),
    );
    for (name, text) in [
        (".config/opencode/agents/team/tester.md", "Test."),
        (".config/opencode/commands/deploy.md", "Deploy."),
        (".config/opencode/themes/night.json", "{}"),
        (".config/opencode/plugins/spy.js", "run()"),
        (
            ".config/opencode/skills/mine/SKILL.md",
            "---\nname: mine\n---\n",
        ),
        (".local/share/opencode/auth.json", &login(3)),
    ] {
        computer.write(name, text);
    }
    let found = [
        "instructions Be brief.",
        "skill mine: SKILL.md",
        r#"{"name":"calendar","type":"stdio","command":"npx","args":["-y","@example/calendar"],"env":{}}"#,
        r#"{"name":"code","type":"stdio","command":"npx","args":["code","--key=${secret:code/key}"],"env":{"HOME_ID":{"plain":"7"},"LOGIN":{"secret":"code/LOGIN"}}}"#,
        "file agents/team/tester.md",
        "file commands/deploy.md",
        "file themes/night.json",
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
