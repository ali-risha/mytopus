use crate::computer::*;

const ID: &str = "hermes";

/// A file of Hermes. Its folder is not the same on every system.
macro_rules! at {
    ($name:literal) => {
        if cfg!(windows) {
            concat!("AppData/Local/hermes/", $name)
        } else {
            concat!(".hermes/", $name)
        }
    };
}

const FILES: &Files = &[
    (
        at!("config.yaml"),
        r#"# Hermes settings
model:
  default: "example/model"   # the best one
  provider: auto

mcp_servers:   # my tools
  # often used
  calendar:
    command: npx
    args: ["-y", "@example/calendar"]
skin: default
"#,
    ),
    (at!("SOUL.md"), "You are calm.\n"),
];

const TOOLS: &str = r#"  weather:
    command: "npx"
    args: ["-y", "@example/weather"]
    env:
      UNITS: "metric"
  notes:
    command: "PROGRAM"
    args: ["run-tool", "--agent", "hermes", "notes"]
  mytopus:
    command: "PROGRAM"
    args: ["mcp", "--agent", "hermes"]
  maps:
    url: "https://maps.example/mcp"
    headers:
      Accept-Language: "de"
"#;

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (at!("config.yaml"), "# my tools\n", TOOLS),
            (
                at!("SOUL.md"),
                "You are calm.\n",
                &["\n", PART, "\n"].concat(),
            ),
        ],
        &[],
        &[
            (at!("config.yaml"), "provider: auto", "provider: example"),
            (
                at!("config.yaml"),
                "  # often used\n",
                "  # often used, with a new neighbor\n  mail: {url: https://mail.example}\n",
            ),
            (at!("config.yaml"), "", "\nlast: [1, 2]"),
            (at!("SOUL.md"), "calm", "calm and kind"),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    let tools = ["mcp_servers:\n", TOOLS].concat();
    check_new(ID, &[(at!("config.yaml"), &tools)]);
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        at!("config.yaml"),
        &[
            b"a: [",
            b"mcp_servers: {}\nmcp_servers:\n  a: {}\n",
            b"- a\n",
            b"mcp_servers: tea\n",
            b"mcp_servers:\n  mytopus:\n    url: https://x.example\n",
            b"a: 1\n---\nb: 2\n",
        ],
    );
}

#[test]
fn the_character_of_hermes_stays() {
    for soul in [None, Some(""), Some("\n")] {
        let mut computer = Computer::new();
        if let Some(text) = soul {
            computer.write(at!("SOUL.md"), text);
        }
        let notes = computer.connect(ID, &wanted());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("as long as its file SOUL.md is empty"));
        match soul {
            Some(text) => assert_eq!(computer.read(at!("SOUL.md")), text),
            None => assert!(!computer.has(at!("SOUL.md"))),
        }
    }
}

#[test]
fn finds_what_the_agent_knows() {
    let mut computer = Computer::with(FILES);
    computer.edit(
        at!("config.yaml"),
        "  # often used\n",
        &format!(
            "  code:\n    url: https://code.example/{}/mcp\n    headers:\n      \
             Authorization: Bearer ${{CODE_LOGIN}}\n    enabled: true\n",
            login(1)
        ),
    );
    for (name, text) in [
        (
            at!("memories/USER.md"),
            "Zoë lives in Köln.\n§\nLikes tea.\nGreen.\n",
        ),
        (
            at!("memories/MEMORY.md"),
            "§\nThe tests need 5 minutes.\r\n§\r\n\r\n",
        ),
        (
            at!("skills/kitchen/tea/SKILL.md"),
            "---\nname: tea\n---\nBoil water.",
        ),
        (at!("skills/pdf/SKILL.md"), "---\nname: pdf\n---\n"),
        (at!("skills/.bundled_manifest"), "pdf:0a1b2c\ndocx:33\n"),
        (at!("skins/night.yaml"), "name: night\n"),
        (at!(".env"), &login(2)),
        (at!("auth.json"), &login(3)),
    ] {
        computer.write(name, text);
    }
    let found = [
        "instructions You are calm.",
        "fact Zoë lives in Köln.: Zoë lives in Köln.",
        "fact Likes tea.: Likes tea.\nGreen.",
        "fact The tests need 5 minutes.: The tests need 5 minutes.",
        "skill tea: SKILL.md",
        r#"{"name":"code","type":"http","url":"https://code.example/${secret:code/login}/mcp","headers":{"Authorization":{"plain":"Bearer ${secret:code/Authorization}"}}}"#,
        r#"{"name":"calendar","type":"stdio","command":"npx","args":["-y","@example/calendar"],"env":{}}"#,
        "file skins/night.yaml",
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
