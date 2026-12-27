use crate::computer::*;

const ID: &str = "grok";

const FILES: &Files = &[
    (
        ".grok/config.toml",
        r#"# My settings
[ui]
theme = "dark"   # better at night

[mcp_servers.calendar]
command = "npx"
args = ["-y", "@example/calendar"]
cwd = '/tmp/Zoë'
enabled = true

[memory]
enabled = true
"#,
    ),
    (".grok/rules/style.md", "# How I work\n\nAsk first.\n"),
];

const TOOLS: &str = r#"[mcp_servers.maps]
url = "https://maps.example/mcp"
headers = { Accept-Language = "de" }

[mcp_servers.mytopus]
command = "PROGRAM"
args = ["mcp", "--agent", "grok"]

[mcp_servers.notes]
command = "PROGRAM"
args = ["run-tool", "--agent", "grok", "notes"]

[mcp_servers.weather]
command = "npx"
args = ["-y", "@example/weather"]
env = { UNITS = "metric" }
"#;

const RULE: &str = ".grok/rules/mytopus.md";

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[(
            ".grok/config.toml",
            "[memory]\nenabled = true\n",
            &["\n", TOOLS].concat(),
        )],
        &[(RULE, &[PART, "\n"].concat())],
        &[
            (".grok/config.toml", "\"dark\"", "\"light\""),
            (".grok/config.toml", "", "\n# new\n[models]\nfast = true\n"),
            (".grok/rules/style.md", "", "\nAnd be kind.\n"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    check_new(
        ID,
        &[(".grok/config.toml", TOOLS), (RULE, &[PART, "\n"].concat())],
    );
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        ".grok/config.toml",
        &[
            b"[mcp_servers",
            b"mcp_servers = 3",
            b"[mcp_servers.mytopus]\ncommand = \"other\"",
            b"\xff\xfe\0",
        ],
    );
}

#[test]
fn finds_what_the_agent_knows() {
    let computer = Computer::with(FILES);
    computer.edit(
        ".grok/config.toml",
        "[memory]\n",
        &format!(
            r#"[mcp_servers.docs]
url = "https://docs.example/mcp"
headers = {{ "X-Api-Key" = "{}", "X-Team" = "${{TEAM}}" }}

[mcp_servers.off]
command = "npx"
enabled = false

[memory]
"#,
            login(1),
        ),
    );
    for (name, text) in [
        // Somebody wrote into our file.
        (RULE, "Be quick."),
        (
            ".grok/memory/MEMORY.md",
            "# Memory\n## Tea\n\nGreen.\n\n## Tests\nTwice.",
        ),
        (".grok/memory/a1b2c3/MEMORY.md", "Of one project."),
        (".grok/memory-v2/topics/cups.md", "Two cups."),
        (".grok/memory-v2/observations/_inbox/x.md", "Not finished."),
        (".grok/auth.json", &login(2)),
        (".grok/mcp_credentials.json", &login(3)),
        (
            ".grok/bundled/skills/built-in/SKILL.md",
            "---\nname: built-in\n---\n",
        ),
        (".grok/skills/mine/SKILL.md", "---\nname: mine\n---\n"),
        // These are found with the agents that they belong to.
        (".claude/skills/other/SKILL.md", "---\nname: other\n---\n"),
        (
            ".cursor/skills/another/SKILL.md",
            "---\nname: another\n---\n",
        ),
        (".grok/agents/tester.md", "Test."),
        (".grok/commands/deploy.md", "Deploy it."),
    ] {
        computer.write(name, text);
    }
    let found = [
        "instructions Be quick.",
        "instructions # How I work\n\nAsk first.",
        "fact Tea: Green.",
        "fact Tests: Twice.",
        "fact Two cups.: Two cups.",
        "skill mine: SKILL.md",
        r#"{"name":"calendar","type":"stdio","command":"npx","args":["-y","@example/calendar"],"env":{}}"#,
        r#"{"name":"docs","type":"http","url":"https://docs.example/mcp","headers":{"X-Api-Key":{"secret":"docs/X-Api-Key"},"X-Team":"${secret:docs/TEAM}"}}"#,
        "file agents/tester.md",
        "file commands/deploy.md",
        "skill deploy: SKILL.md",
    ];
    check_found(computer, ID, &found);
}
