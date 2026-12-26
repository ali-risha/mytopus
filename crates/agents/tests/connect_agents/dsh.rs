use crate::computer::*;

const ID: &str = "dsh";
const PATCH: &str = ".dsh/cordis.patch.yml";

const FILES: &Files = &[
    (
        PATCH,
        r#"# My additions
- insert:
    - id: calendar   # often used
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: calendar
        transport: stdio
        command: npx
        args: [-y, '@example/calendar']
"#,
    ),
    (".dsh/AGENTS.md", "Be brief.\nAlways."),
];

const TOOLS: &str = r#"- insert:
    - id: "mytopus-tool-maps"
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: "maps"
        transport: "streamable-http"
        url: "https://maps.example/mcp"
        headers:
          Accept-Language: "de"
- insert:
    - id: "mytopus"
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: "mytopus"
        transport: "stdio"
        command: "PROGRAM"
        args: ["mcp", "--agent", "dsh"]
- insert:
    - id: "mytopus-tool-notes"
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: "notes"
        transport: "stdio"
        command: "PROGRAM"
        args: ["run-tool", "--agent", "dsh", "notes"]
- insert:
    - id: "mytopus-tool-weather"
      name: "@deepseek-ai/dsh-mcp-client"
      config:
        serverName: "weather"
        transport: "stdio"
        command: "npx"
        args: ["-y", "@example/weather"]
        env:
          UNITS: "metric"
"#;

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (PATCH, "args: [-y, '@example/calendar']\n", TOOLS),
            (".dsh/AGENTS.md", "Always.", &["\n\n", PART].concat()),
        ],
        &[],
        &[
            (PATCH, "# often used", "# used every day"),
            (
                PATCH,
                "",
                "- insert:\n    - id: mine\n      name: '@example/plugin'\n",
            ),
            (".dsh/AGENTS.md", "Be brief", "Be kind"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    let part = [PART, "\n"].concat();
    check_new(ID, &[(PATCH, TOOLS), (".dsh/AGENTS.md", &part)]);
}

/// DeepSeek Harness does not start if this file is there without a list in it.
#[test]
fn a_list_stays_a_list() {
    for text in ["[]\n", "# nothing yet\n[]"] {
        let mut computer = Computer::with(&[(PATCH, text)]);
        computer.connect(ID, &wanted());
        assert!(computer.read(PATCH).contains("mcp"));
        computer.disconnect(ID);
        assert_eq!(computer.read(PATCH), text);
    }
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        PATCH,
        &[
            b"insert: []\n",
            b"- insert: [\n",
            b"- insert:\n    - id: x\n      name: '@deepseek-ai/dsh-mcp-client'\n      config: {serverName: mytopus, transport: stdio, command: other}\n",
        ],
    );
}

#[test]
fn finds_what_the_agent_knows() {
    let mut computer = Computer::with(FILES);
    computer.edit(
        PATCH,
        "",
        &format!(
            r#"- insert:
    - id: code
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: code
        transport: streamable-http
        url: https://code.example/mcp
        headers:
          Authorization: Bearer {}
    - id: other
      name: '@example/plugin'
      config: {{serverName: other, command: npx}}
"#,
            login(1)
        ),
    );
    computer.write(".dsh/skills/mine/SKILL.md", "---\nname: mine\n---\n");
    computer.write(".dsh/auth.json", login(2));
    let found = [
        "instructions Be brief.\nAlways.",
        "skill mine: SKILL.md",
        r#"{"name":"calendar","type":"stdio","command":"npx","args":["-y","@example/calendar"],"env":{}}"#,
        r#"{"name":"code","type":"http","url":"https://code.example/mcp","headers":{"Authorization":{"plain":"Bearer ${secret:code/Authorization}"}}}"#,
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
