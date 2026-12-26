use crate::computer::*;

const ID: &str = "claude-desktop";

/// The settings file. Its folder is not the same on every system.
const FILE: &str = if cfg!(windows) {
    "AppData/Roaming/Claude/claude_desktop_config.json"
} else {
    ".config/Claude/claude_desktop_config.json"
};

const TOOLS: &str = r#"
    "maps": {
      "command": "PROGRAM",
      "args": ["run-tool", "--agent", "claude-desktop", "maps"]
    },
    "mytopus": {
      "command": "PROGRAM",
      "args": ["mcp", "--agent", "claude-desktop"]
    },
    "notes": {
      "command": "PROGRAM",
      "args": ["run-tool", "--agent", "claude-desktop", "notes"]
    },
    "weather": {
      "command": "npx",
      "args": ["-y", "@example/weather"],
      "env": {
        "UNITS": "metric"
      }
    }"#;

#[test]
fn only_our_part_changes() {
    check_agent(
        ID,
        &[(
            FILE,
            r#"{
  "globalShortcut": "Alt+Space",
  "mcpServers": {
  }
}"#,
        )],
        // The section was empty, but not in one piece. The empty line shows how it was before.
        &[(FILE, "\"mcpServers\": {", &[TOOLS, "\n  "].concat())],
        &[],
        &[(FILE, "Alt+Space", "Alt+C")],
    );
}

#[test]
fn starts_without_any_files() {
    let text = ["{\n  \"mcpServers\": {", TOOLS, "\n  }\n}\n"].concat();
    check_new(ID, &[(FILE, &text)]);
}

#[test]
fn unknown_formats_are_refused() {
    check_refused(
        ID,
        FILE,
        &[
            b"{\"mcpServers\": {},}",
            b"/* x */ {}",
            b"{\"mcpServers\": {\"mytopus\": {\"command\": \"x\"}}}",
        ],
    );
}

/// Installed from the store of Windows, the app reads the file in another folder.
#[cfg(windows)]
#[test]
fn both_ways_to_install_it_work() {
    const STORE: &str = "AppData/Local/Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude/\
                         claude_desktop_config.json";
    let mut computer = Computer::with(&[(STORE, "{}\r\n")]);
    assert!(agent(ID).detect(&computer.machine).installed);
    computer.connect(ID, &wanted());
    assert!(computer.read(STORE).contains("mytopus.exe"));
    assert!(!computer.has(FILE));
    // The person installs the other one, too.
    computer.write(FILE, "{ }");
    computer.connect(ID, &wanted());
    assert!(computer.read(FILE).contains("mytopus.exe"));
    computer.disconnect(ID);
    assert_eq!(computer.read(STORE), "{}\r\n");
    assert_eq!(computer.read(FILE), "{ }");
}

#[test]
fn finds_what_the_agent_knows() {
    let text = format!(
        r#"{{"mcpServers": {{
            "code": {{"command": "docker", "args": ["run", "-e", "KEY={}", "code"]}},
            "files": {{"command": "npx", "args": ["files", "/home/zoë/Notes"]}}
        }}}}"#,
        login(1)
    );
    let mut computer = Computer::with(&[(FILE, &text)]);
    let found = [
        r#"{"name":"code","type":"stdio","command":"docker","args":["run","-e","KEY=${secret:code/KEY}","code"],"env":{}}"#,
        r#"{"name":"files","type":"stdio","command":"npx","args":["files","/home/zoë/Notes"],"env":{}}"#,
    ];
    assert_eq!(computer.found(ID), found);
    computer.connect(ID, &wanted());
    assert_eq!(computer.found(ID), found);
}
