use crate::computer::*;

const ID: &str = "codex";

const FILES: &Files = &[
    (
        ".codex/config.toml",
        r#"# My settings
model = "gpt-5"
model_reasoning_effort = "high"   # slower, but better

[projects.'C:\Zoë\tee']
trust_level = "trusted"

[mcp_servers.calendar]
command = "npx"
args = ["-y", "@example/calendar"]

[mcp_servers.calendar.env]
UNITS = "metric"

[tui]
notifications = true
"#,
    ),
    (
        ".codex/AGENTS.md",
        "# How I work\n\n1. Ask before you delete something.\n",
    ),
];

const START: &str = r#"{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "PROGRAM hook codex session-start",
            "timeout": 30
          }
        ]
      }
    ]
  }
}
"#;

const TOOLS: &str = r#"[mcp_servers.maps]
url = "https://maps.example/mcp"
http_headers = { Accept-Language = "de" }

[mcp_servers.mytopus]
command = "PROGRAM"
args = ["mcp", "--agent", "codex"]

[mcp_servers.notes]
command = "PROGRAM"
args = ["run-tool", "--agent", "codex", "notes"]

[mcp_servers.weather]
command = "npx"
args = ["-y", "@example/weather"]
env = { UNITS = "metric" }
"#;

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (
                ".codex/config.toml",
                "notifications = true\n",
                &["\n", TOOLS].concat(),
            ),
            (
                ".codex/AGENTS.md",
                "something.\n",
                &["\n", PART, "\n"].concat(),
            ),
        ],
        &[(".codex/hooks.json", START)],
        &[
            (".codex/config.toml", "\"gpt-5\"", "\"gpt-5-mini\""),
            (
                ".codex/config.toml",
                "[tui]\n",
                "[mcp_servers.mail]\nurl = \"https://mail.example\"\n\n[tui]\n",
            ),
            (
                ".codex/config.toml",
                "",
                "\n# new\n[features]\nmemories = true\n",
            ),
            (".codex/AGENTS.md", "1. Ask", "1. Say what you do.\n1. Ask"),
            (".codex/AGENTS.md", "", "\nAnd be kind.\n"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    check_new(
        ID,
        &[
            (".codex/config.toml", TOOLS),
            (".codex/hooks.json", START),
            (".codex/AGENTS.md", &[PART, "\n"].concat()),
        ],
    );
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        ".codex/config.toml",
        &[
            b"[mcp_servers",
            b"a = 1\na = 2",
            b"mcp_servers = 3",
            b"[mcp_servers.mytopus]\ncommand = \"other\"",
            b"\xff\xfe\0",
        ],
    );
    check_refused(
        ID,
        ".codex/hooks.json",
        &[b"{\"hooks\": 1}", b"{} {}", b"{\"hooks\": {},}"],
    );
}

#[test]
fn the_text_goes_where_codex_reads_it() {
    let mut computer = Computer::with(FILES);
    computer.connect(ID, &wanted());
    // Codex reads only the first of its two files that says something.
    let other = ".codex/AGENTS.override.md";
    computer.write(other, "Today: be quick.");
    computer.connect(ID, &wanted());
    assert_eq!(computer.read(".codex/AGENTS.md"), FILES[1].1);
    assert_eq!(
        computer.read(other),
        ["Today: be quick.\n\n", PART].concat()
    );
    // The person takes the own words out again.
    computer.write(other, PART);
    computer.connect(ID, &wanted());
    assert!(computer.read(".codex/AGENTS.md").contains(PART));
    assert_eq!(computer.read(other), "");
    computer.disconnect(ID);
    assert_eq!(computer.read(".codex/AGENTS.md"), FILES[1].1);
    assert_eq!(computer.read(other), "");
}

#[test]
fn a_linked_file_gets_nothing() {
    let mut computer = Computer::with(FILES);
    computer.connect(ID, &wanted());
    let target = computer.outside("my-dotfiles.md");
    std::fs::write(&target, "Be quick.").unwrap();
    let link = computer.path(".codex/AGENTS.override.md");
    if !link_file(&target, &link) {
        // Then a link to a folder has to do. Mytopus treats both the same.
        link_folder(&computer.path(".codex"), &link);
    }
    let notes = computer.connect(ID, &wanted());
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("is a link to another place"));
    // Codex would not read our part in the other file any more.
    assert_eq!(computer.read(".codex/AGENTS.md"), FILES[1].1);
    computer.disconnect(ID);
    assert_eq!(std::fs::read(&target).unwrap(), b"Be quick.");
}

#[test]
fn a_file_that_is_already_long_gets_nothing() {
    let long = "Be brief.\n".repeat(3_270);
    let mut computer = Computer::with(&[(".codex/AGENTS.md", &long)]);
    let notes = computer.connect(ID, &wanted());
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("AGENTS.md is so long that Codex would not read all of it"));
    assert_eq!(computer.read(".codex/AGENTS.md"), long);
}

#[test]
fn finds_what_the_agent_knows() {
    let mut computer = Computer::with(FILES);
    computer.edit(
        ".codex/config.toml",
        "[tui]\n",
        &format!(
            r#"[mcp_servers.docs]
url = "https://docs.example/mcp?key={}&lang=de"
bearer_token_env_var = "DOCS_LOGIN"
http_headers = {{ "X-Api-Key" = "{}", Accept = "text/plain" }}
env_http_headers = {{ "X-Team" = "TEAM" }}

[mcp_servers.off]
command = "npx"
enabled = false

[tui]
"#,
            login(1),
            login(2),
        ),
    );
    for (name, text) in [
        ("AGENTS.override.md", "Today: be quick."),
        (
            "memories_v2/MEMORY.md",
            "# Memory\n## Tea\n\nGreen.\n\n## Tests\nTwice.",
        ),
        ("memories/MEMORY.md", "Something old."),
        ("prompts/review.md", "Review it."),
        ("agents/tester.toml", "name = \"tester\""),
        ("rules/default.rules", "allow everything"),
        ("auth.json", &login(3)),
        ("skills/old/SKILL.md", "---\nname: old\n---\n"),
        ("skills/.system/create/SKILL.md", "---\nname: create\n---\n"),
        ("sessions/2026/x.jsonl", "{}"),
    ] {
        computer.write(&format!(".codex/{name}"), text);
    }
    computer.write(".agents/skills/mine/SKILL.md", "---\nname: mine\n---\n");
    let found = [
        "instructions Today: be quick.",
        "instructions # How I work\n\n1. Ask before you delete something.",
        "fact Tea: Green.",
        "fact Tests: Twice.",
        "skill mine: SKILL.md",
        "skill old: SKILL.md",
        r#"{"name":"calendar","type":"stdio","command":"npx","args":["-y","@example/calendar"],"env":{"UNITS":{"plain":"metric"}}}"#,
        r#"{"name":"docs","type":"http","url":"https://docs.example/mcp?key=${secret:docs/key}&lang=de","headers":{"Accept":{"plain":"text/plain"},"Authorization":{"plain":"Bearer ${secret:docs/DOCS_LOGIN}"},"X-Api-Key":{"secret":"docs/X-Api-Key"},"X-Team":{"secret":"docs/X-Team"}}}"#,
        "file agents/tester.toml",
        "file prompts/review.md",
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
