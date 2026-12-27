use std::path::PathBuf;

use crate::computer::*;

const ID: &str = "claude-code";

pub const FILES: &Files = &[
    (
        ".claude.json",
        r#"{
  "numStartups": 12,
  "tipsHistory": { "new-user": 3 },
  "mcpServers": {
    "calendar": {
      "type": "stdio",
      "command": "npx",
      "args": ["-y", "@example/calendar"]
    }
  },
  "projects": {
    "/home/zoë/tee": { "allowedTools": [ ], "mcpServers": {} }
  }
}
"#,
    ),
    (
        ".claude/settings.json",
        r#"{
	"model": "opus",
	"hooks": {
		"SessionStart": [
			{ "matcher": "startup", "hooks": [{ "type": "command", "command": "date" }] }
		],
		"Stop": []
	}
}"#,
    ),
    (".claude/CLAUDE.md", "# Zoë\n\nBe brief.  \n\n* @~/rules.md"),
    (".claude/skills/mine/SKILL.md", "---\nname: mine\n---\n"),
];

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        FILES,
        &[
            (
                ".claude.json",
                "\"@example/calendar\"]\n    }",
                r#",
    "maps": {
      "type": "http",
      "url": "https://maps.example/mcp",
      "headers": {
        "Accept-Language": "de"
      }
    },
    "mytopus": {
      "type": "stdio",
      "command": "PROGRAM",
      "args": ["mcp", "--agent", "claude-code"]
    },
    "notes": {
      "type": "stdio",
      "command": "PROGRAM",
      "args": ["run-tool", "--agent", "claude-code", "notes"]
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
                ".claude/settings.json",
                r#""command": "date" }] }"#,
                r#",
			{
				"hooks": [
					{
						"type": "command",
						"command": "PROGRAM",
						"args": ["hook", "claude-code", "session-start"],
						"timeout": 30
					}
				]
			}"#,
            ),
            (
                ".claude/CLAUDE.md",
                "* @~/rules.md",
                &["\n\n", PART].concat(),
            ),
        ],
        &[],
        &[
            (".claude.json", "\"numStartups\": 12", "\"numStartups\": 13"),
            (
                ".claude.json",
                "\"mcpServers\": {}",
                "\"mcpServers\": {\"x\": {}}",
            ),
            (".claude/settings.json", "\"opus\"", "\"sonnet\""),
            (
                ".claude/CLAUDE.md",
                "Be brief.  \n",
                "Be brief.\nBe kind.\n",
            ),
        ],
    );
}

#[test]
fn starts_without_any_files() {
    let part = [PART, "\n"].concat();
    check_new(
        ID,
        &[
            (".claude/CLAUDE.md", &part),
            (
                ".claude/settings.json",
                r#"{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "PROGRAM",
            "args": ["hook", "claude-code", "session-start"],
            "timeout": 30
          }
        ]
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
        ".claude.json",
        &[
            b"{",
            b"[]",
            b"{\"a\": 1,}",
            b"{\"mcpServers\": []}",
            b"{\"mcpServers\": {}, \"mcpServers\": {}}",
            b"{\"mcpServers\": {\"mytopus\": {\"command\": \"something else\"}}}",
            b"\xff\xfe{\0}\0",
        ],
    );
    check_refused(
        ID,
        ".claude/settings.json",
        &[
            b"// a comment\n{}",
            b"{\"hooks\": []}",
            b"{\"hooks\": {\"SessionStart\": {}}}",
        ],
    );
    check_refused(
        ID,
        ".claude/CLAUDE.md",
        &[
            b"\xe9",
            b"<!-- mytopus:end -->",
            b"<!-- mytopus:start -->\nx",
            b"<!-- mytopus:start -->\n<!-- mytopus:end -->\n<!-- mytopus:start -->\n<!-- mytopus:end -->",
        ],
    );
}

#[test]
fn the_person_and_the_agent_change_our_entries() {
    let mut computer = Computer::with(FILES);
    computer.connect(ID, &wanted());
    // Something new in our own entry is no reason to leave it alone, a different value is.
    computer.edit(
        ".claude.json",
        "\"mcp\", \"--agent\", \"claude-code\"]",
        "\"mcp\", \"--agent\", \"claude-code\"],\n      \"alwaysAllow\": [\"search\"]",
    );
    computer.edit(".claude.json", "@example/weather", "@example/weather@2");
    computer.edit(".claude/settings.json", "\"timeout\": 30", "\"timeout\": 5");
    computer.edit(".claude/CLAUDE.md", "- Likes short answers\n", "");
    let edited = computer.tree();

    let notes = computer.connect(ID, &wanted());
    assert_eq!(
        notes,
        [
            "You changed the tool connection \"weather\" in Claude Code, so Mytopus leaves it as \
             it is.",
            "You changed the Mytopus start note in Claude Code, so Mytopus leaves it as it is.",
        ]
    );
    for name in [".claude.json", ".claude/settings.json"] {
        assert_eq!(
            computer.read(name).as_bytes(),
            edited[name].as_ref().unwrap()
        );
    }
    assert!(computer.read(".claude/CLAUDE.md").ends_with(PART));

    // What starts Mytopus goes in any case, because it would be of no use without it.
    let notes = computer.disconnect(ID);
    assert_eq!(
        notes,
        ["You changed the tool connection \"weather\" in Claude Code, so it stays."]
    );
    let tools = computer.read(".claude.json");
    assert!(tools.contains("@example/weather@2") && !tools.contains("mytopus"));
    for (name, text) in &FILES[1..] {
        assert_eq!(computer.read(name), *text);
    }
}

#[test]
fn connections_the_person_already_has_stay_theirs() {
    let own = r#"{"mcpServers": {
        "weather": {"command": "npx", "args": ["-y", "@example/weather"], "env": {"UNITS": "metric"}, "type": "stdio"},
        "maps": {"type": "http", "url": "https://elsewhere.example"}
    }}"#;
    let mut computer = Computer::with(&[(".claude.json", own)]);
    let notes = computer.connect(ID, &wanted());
    assert_eq!(
        notes,
        [
            "Claude Code already has a different tool connection named \"maps\". It stays as it \
             is."
        ]
    );
    assert_eq!(computer.record(ID).tools, ["mytopus", "notes"]);
    computer.connect(ID, &wanted_later());
    computer.disconnect(ID);
    assert_eq!(computer.read(".claude.json"), own);

    // The same ones, but with the login itself, and without a word that can be left out.
    let own = format!(
        r#"{{"mcpServers": {{
        "weather": {{"command": "npx", "args": ["-y", "@example/weather"], "env": {{"UNITS": "metric"}}}},
        "notes": {{"type": "http", "url": "https://notes.example/mcp", "headers": {{"Authorization": "{}"}}}}
    }}}}"#,
        login(1)
    );
    let mut computer = Computer::with(&[(".claude.json", &own)]);
    assert_eq!(computer.connect(ID, &wanted()), [""; 0]);
    assert_eq!(computer.record(ID).tools, ["maps", "mytopus"]);
    computer.disconnect(ID);
    assert_eq!(computer.read(".claude.json"), own);
}

#[test]
fn a_lost_record_is_no_problem() {
    let mut computer = Computer::with(FILES);
    let mut wanted = nothing();
    wanted.hooks = true;
    computer.connect(ID, &wanted);
    let before = computer.tree();
    computer.forget(ID);
    computer.connect(ID, &wanted);
    check_same(&computer.tree(), &before);
    computer.forget(ID);
    computer.disconnect(ID);
    check_same(&computer.tree(), &Computer::with(FILES).tree());
}

#[test]
fn names_that_do_not_work_are_left_out() {
    let mut computer = Computer::new();
    let mut wanted = nothing();
    for name in [
        "workspace",
        "with space",
        "über",
        "",
        "-x",
        "mytopus",
        "good",
        "good",
        &"x".repeat(200),
    ] {
        let mut tool = crate::computer::wanted().tools.remove(0);
        tool.name = name.to_owned();
        wanted.tools.push(tool);
    }
    let notes = computer.connect(ID, &wanted);
    assert_eq!(notes.len(), 8);
    assert_eq!(
        notes[..2],
        [
            "The tool connection \"workspace\" was left out, because Claude Code uses this name \
             for something else.",
            "The tool connection \"with space\" was left out, because Claude Code may not be able \
             to use this name. A short one with just the letters a to z, digits and dashes works \
             everywhere."
        ]
    );
    assert_eq!(computer.record(ID).tools, ["good", "mytopus"]);
}

#[test]
fn a_moved_settings_folder_is_found() {
    let mut computer = Computer::new();
    let folder = computer.path("Einstellungen/claude ü");
    let folder = folder.to_str().unwrap().to_owned();
    computer
        .machine
        .vars
        .insert("CLAUDE_CONFIG_DIR".into(), folder.clone());
    assert!(!agent(ID).detect(&computer.machine).installed);
    computer.connect(ID, &wanted());
    let detected = agent(ID).detect(&computer.machine);
    assert!(detected.installed);
    assert_eq!(detected.folder, Some(PathBuf::from(folder)));
    for name in [".claude.json", "CLAUDE.md", "skills/tea-time/SKILL.md"] {
        assert!(computer.has(&format!("Einstellungen/claude ü/{name}")));
    }
    assert!(!computer.has(".claude"));
    assert!(!computer.has(".claude.json"));
}

#[test]
fn finds_what_the_agent_knows() {
    let computer = Computer::with(FILES);
    let (first, second) = (login(1), login(2));
    computer.write(
        ".claude.json",
        format!(
            r#"{{
  "oauthAccount": {{"emailAddress": "zoe@example.com", "token": "{first}"}},
  "mcpServers": {{
    "code": {{"command": "npx", "args": ["code", "--key", "{first}"], "env": {{"CODE_TOKEN": "{second}", "MODE": "fast"}}}},
    "off": {{"command": "npx", "disabled": true}},
    "old-mytopus": {{"command": "/somewhere/else/mytopus", "args": ["mcp"]}}
  }}
}}"#
        ),
    );
    for (name, text) in [
        (
            "projects/-home-zoe-tee/memory/MEMORY.md",
            "# Memory\n\n- [Tea](tea.md): how Zoë likes it\n\n## Tests\n\nRun them twice.\n\n## Port\n\n8080\n",
        ),
        (
            "projects/-home-zoe-tee/memory/tea.md",
            "---\nname: tea\ndescription: Zoë drinks green tea\ntype: user\n---\n\nNo sugar.\n",
        ),
        (
            "projects/-home-zoe-tee/1234.jsonl",
            "{\"type\": \"user\"}\n",
        ),
        ("agent-memory/reviewer/MEMORY.md", "Checks commas first."),
        ("rules/style.md", "Use tabs.\n"),
        (
            "rules/web/css.md",
            "---\npaths:\n  - \"**/*.css\"\n---\nNo colors by name.\n",
        ),
        ("agents/reviewer.md", "---\nname: reviewer\n---\nReview.\n"),
        ("commands/deploy.md", "Deploy it."),
        ("keybindings.json", "{\"bindings\": []}"),
        (".credentials.json", &login(3)),
        ("settings.local.json", "{}"),
        ("skills/mine/run.sh", "echo"),
        ("skills/mine/.git/config", "x"),
    ] {
        computer.write(&format!(".claude/{name}"), text);
    }
    let found = [
        "instructions # Zoë\n\nBe brief.  \n\n* @~/rules.md",
        "instructions Use tabs.",
        "file rules/web/css.md",
        "fact Tests: Run them twice.",
        "fact Port: 8080",
        "fact Zoë drinks green tea: No sugar.",
        "fact Checks commas first.: Checks commas first.",
        "skill mine: SKILL.md, run.sh",
        r#"{"name":"code","type":"stdio","command":"npx","args":["code","--key","${secret:code/key}"],"env":{"CODE_TOKEN":{"secret":"code/CODE_TOKEN"},"MODE":"fast"}}"#,
        "file agents/reviewer.md",
        "file commands/deploy.md",
        "file keybindings.json",
        "skill deploy: SKILL.md",
    ];
    check_found(computer, ID, &found);
}
