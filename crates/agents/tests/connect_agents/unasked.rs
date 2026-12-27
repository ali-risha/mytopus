//! The permission to use Mytopus without asking: only our own entry comes and goes, and what the
//! person has chosen always counts.

use std::fs;

use mytopus_agents::connectors::all;
use mytopus_agents::{Record, Tool, Wanted};

use crate::computer::*;

/// Where an agent keeps it, and what stands there.
struct Case {
    id: &'static str,
    file: &'static str,
    /// Files of somebody who already uses the agent: the text, what is new in it, and behind which
    /// part of the text.
    files: &'static [(&'static str, &'static str, &'static str)],
    /// Our entry in a list, as it is written there. Empty for the one that is no list.
    entry: &'static str,
}

const CASES: [Case; 4] = [
    Case {
        id: "claude-code",
        file: ".claude/settings.json",
        files: &[
            (
                "{\n  \"model\": \"opus\",\n  \"permissions\": {\n    \"deny\": \
                 [\"mcp__mytopus__forget\"],\n    \"allow\": [\n      \"Bash(ls:*)\",\n      \
                 \"mcp__mytopus__recall\"\n    ],\n    \"ask\": [\"mcp__mytopus__task\"]\n  }\n}\n",
                ",\n      \"mcp__mytopus__*\"",
                "\"mcp__mytopus__recall\"",
            ),
            (
                "{\"permissions\": {\"allow\": [], \"defaultMode\": \"plan\"}}",
                "\"mcp__mytopus__*\"",
                "\"allow\": [",
            ),
            (
                "{\n\t\"permissions\": {\n\t\t\"deny\": [\"WebFetch\"]\n\t}\n}",
                ",\n\t\t\"allow\": [\"mcp__mytopus__*\"]",
                "[\"WebFetch\"]",
            ),
        ],
        entry: "\"mcp__mytopus__*\"",
    },
    Case {
        id: "grok",
        file: ".grok/config.toml",
        files: &[
            (
                "# Mine\n[permission] # careful\nallow = [\n  \"Bash(ls)\", # often, daily\n  \
                 'Read(*)',\n]\ndeny = [\"MCPTool(mytopus__forget)\"]\n\n[ui]\ntheme = \"x\"\n",
                ", \"MCPTool(mytopus__*)\"",
                "'Read(*)'",
            ),
            (
                "[permission]\nask = [\"MCPTool(mytopus__*)\"]\n\n[ui]\nx = 1 # one\n",
                "\nallow = [\"MCPTool(mytopus__*)\"]",
                "ask = [\"MCPTool(mytopus__*)\"]",
            ),
        ],
        entry: "\"MCPTool(mytopus__*)\"",
    },
    Case {
        id: "antigravity",
        file: ".gemini/antigravity-cli/settings.json",
        files: &[
            (
                "{\n    // Mine\n    \"permissions\": {\n        \"allow\": [\"command(ls)\", \
                 /* x */ ],\n        \"deny\": [\"mcp(mytopus/forget)\"],\n    },\n}\n",
                " \"mcp(mytopus/*)\",",
                "/* x */",
            ),
            (
                "{\"permissions\": {\"ask\": [\"mcp(*)\"]}}",
                ", \"allow\": [\"mcp(mytopus/*)\"]",
                "[\"mcp(*)\"]",
            ),
        ],
        entry: "\"mcp(mytopus/*)\"",
    },
    Case {
        id: "codex",
        file: ".codex/config.toml",
        files: &[(
            "# Mine\nmodel = \"x\"\n\n[mcp_servers.own]\ncommand = \"own\"\n\
             default_tools_approval_mode = \"prompt\" # careful\n",
            "",
            "",
        )],
        entry: "",
    },
];

const CODEX_LINE: &str = "default_tools_approval_mode = \"approve\"\n";

fn unasked(wanted: Wanted) -> Wanted {
    Wanted {
        unasked: true,
        ..wanted
    }
}

/// A computer on which the agent is, together with its program for the terminal.
fn computer() -> Computer {
    Computer::with(&[(".gemini/antigravity-cli/x", "")])
}

fn reasons(computer: &Computer, id: &str, wanted: &Wanted) -> Vec<String> {
    let plan = computer.plan(id, wanted).unwrap();
    plan.changes.into_iter().map(|change| change.why).collect()
}

#[test]
fn only_our_entry_comes_and_goes() {
    for case in &CASES {
        let (id, file) = (case.id, case.file);
        for (text, new, place) in case.files {
            for line_ends in [str::to_owned, windows] {
                let mut computer = computer();
                computer.write(file, line_ends(text));
                let before = computer.tree();
                // First the rest, to see the permission alone.
                computer.connect(id, &wanted());
                let without = computer.tree();
                let text = computer.read(file);
                let expected = match case.entry {
                    "" => text.replace(
                        &line_ends("\"codex\"]\n\n[mcp_servers.n"),
                        &line_ends(&format!("\"codex\"]\n{CODEX_LINE}\n[mcp_servers.n")),
                    ),
                    _ => replaced(
                        &text,
                        &line_ends(place),
                        &line_ends(&[*place, new].concat()),
                    ),
                };
                assert_ne!(expected, text);

                let wanted = unasked(wanted());
                let why = reasons(&computer, id, &wanted);
                let name = agent(id).name();
                assert_eq!(why, [format!("Lets {name} use Mytopus without asking")]);
                assert_eq!(computer.connect(id, &wanted), [""; 0], "{id}");
                assert_eq!(computer.read(file), expected, "{id}");

                // Later, the person switches it off again.
                let why = reasons(&computer, id, &crate::computer::wanted());
                let again = format!("Lets {name} ask again before it uses Mytopus");
                assert_eq!(why, [again]);
                computer.connect(id, &crate::computer::wanted());
                check_same(&computer.tree(), &without);

                // Everything at once, with news from the brain in between.
                computer.connect(id, &wanted);
                computer.connect(id, &unasked(wanted_later()));
                computer.connect(id, &unasked(nothing()));
                computer.connect(id, &wanted);
                assert_eq!(computer.disconnect(id), [""; 0], "{id}");
                check_same(&computer.tree(), &before);
            }
        }
    }
}

#[test]
fn a_new_file_goes_away_again() {
    for case in &CASES {
        let mut computer = computer();
        let before = computer.tree();
        computer.connect(case.id, &unasked(nothing()));
        let entry = match case.entry {
            "" => CODEX_LINE,
            entry => entry,
        };
        assert_eq!(computer.read(case.file).matches(entry).count(), 1);
        computer.disconnect(case.id);
        check_same(&computer.tree(), &before);
    }
}

/// The name in the permission has to be the one under which the agent knows Mytopus.
#[test]
fn it_is_about_the_connection_that_we_write() {
    for case in &CASES {
        let mut computer = computer();
        computer.connect(case.id, &unasked(nothing()));
        let record = computer.record(case.id);
        assert_eq!(record.tools.len(), 1);
        let name = &record.tools[0];
        let written = record.entries[&computer.path(case.file)]["use without asking"].clone();
        let expected = match case.id {
            "claude-code" => format!("mcp__{name}__*"),
            "grok" => format!("MCPTool({name}__*)"),
            "antigravity" => format!("mcp({name}/*)"),
            _ => {
                let table = format!("[mcp_servers.{name}]\n");
                let text = computer.read(case.file);
                let (_, table) = text.split_once(&table).unwrap();
                assert!(table.split("\n\n").next().unwrap().contains(CODEX_LINE));
                "approve".to_owned()
            }
        };
        assert_eq!(written, expected);
    }
}

#[test]
fn the_entry_of_the_person_stays() {
    for case in CASES.iter().filter(|case| !case.entry.is_empty()) {
        let (id, file) = (case.id, case.file);
        let (text, new, place) = case.files[0];
        let mut computer = computer();
        let text = replaced(text, place, &[place, new].concat());
        computer.write(file, &text);
        let before = computer.tree();
        computer.connect(id, &unasked(nothing()));
        assert_eq!(computer.read(file).matches(case.entry).count(), 1, "{id}");
        computer.connect(id, &nothing());
        assert_eq!(computer.read(file).matches(case.entry).count(), 1, "{id}");
        computer.disconnect(id);
        check_same(&computer.tree(), &before);
    }
}

/// Somebody who takes the permission back in the agent must not get it again at the next refresh.
#[test]
fn what_the_person_takes_back_stays_away() {
    for case in &CASES {
        let (id, file) = (case.id, case.file);
        let mut computer = computer();
        if case.entry.is_empty() {
            computer.connect(id, &unasked(nothing()));
            computer.edit(file, "\"approve\"", "\"prompt\"");
        } else {
            let (text, new, place) = case.files[0];
            computer.write(file, text);
            computer.connect(id, &unasked(nothing()));
            computer.edit(file, &[place, new].concat(), place);
        }
        let edited = computer.tree();
        let notes = computer.connect(id, &unasked(nothing()));
        assert_eq!(notes.len(), 1, "{id}: {notes:?}");
        assert!(notes[0].contains("switch it off here"), "{notes:?}");
        assert_eq!(computer.connect(id, &unasked(nothing())), notes);
        check_same(&computer.tree(), &edited);

        // Off and on again is a new decision, unless there is something else in its place.
        computer.connect(id, &nothing());
        check_same(&computer.tree(), &edited);
        let notes = computer.connect(id, &unasked(nothing()));
        if case.entry.is_empty() {
            assert!(notes[0].contains("already chose"), "{notes:?}");
            check_same(&computer.tree(), &edited);
        } else {
            assert_eq!(notes, [""; 0]);
            assert_eq!(computer.read(file).matches(case.entry).count(), 1);
        }
    }
}

#[test]
fn a_file_with_an_unknown_form_stays_as_it_is() {
    for (id, file, text) in [
        (
            "claude-code",
            ".claude/settings.json",
            "{\"permissions\": []}",
        ),
        (
            "claude-code",
            ".claude/settings.json",
            "{\"permissions\": {\"allow\": \"Bash\"}}",
        ),
        ("grok", ".grok/config.toml", "permission = { deny = [] }\n"),
        ("grok", ".grok/config.toml", "[[permission.allow]]\na = 1\n"),
        ("grok", ".grok/config.toml", "permission = \"all\"\n"),
        (
            "antigravity",
            ".gemini/antigravity-cli/settings.json",
            "{\"permissions\": ",
        ),
        (
            "antigravity",
            ".gemini/antigravity-cli/settings.json",
            "{\"permissions\": {\"allow\": {}}}",
        ),
    ] {
        let mut computer = computer();
        computer.write(file, text);
        let before = computer.tree();
        computer.connect(id, &nothing());
        let without = computer.tree();
        let notes = computer.connect(id, &unasked(nothing()));
        assert_eq!(notes.len(), 1, "{id}, {text}: {notes:?}");
        assert!(notes[0].contains("stays as it is"), "{notes:?}");
        check_same(&computer.tree(), &without);
        computer.disconnect(id);
        check_same(&computer.tree(), &before);
    }
}

/// The person made the file unreadable for us after we wrote into it.
#[test]
fn a_part_that_can_not_be_removed_is_named() {
    let file = ".gemini/antigravity-cli/settings.json";
    let mut computer = computer();
    computer.connect("antigravity", &unasked(nothing()));
    computer.edit(file, "\"mcp(mytopus/*)\"", "\"mcp(mytopus/*)\" oops");
    let notes = computer.connect("antigravity", &nothing());
    assert!(notes[0].contains("delete \"mcp(mytopus/*)\""), "{notes:?}");
    // It is still known, so it goes as soon as the file can be read again.
    computer.edit(file, " oops", "");
    computer.connect("antigravity", &nothing());
    assert!(!computer.has(file));
}

#[test]
fn a_file_behind_a_link_stays_as_it_is() {
    let mut computer = computer();
    let target = computer.outside("settings.json");
    fs::write(&target, "{}").unwrap();
    let link = computer.path(".gemini/antigravity-cli/settings.json");
    if !link_file(&target, &link) {
        return; // Windows does not let everybody make one.
    }
    let notes = computer.connect("antigravity", &unasked(nothing()));
    assert!(notes[0].contains("is a link to another place"), "{notes:?}");
    assert_eq!(fs::read(&target).unwrap(), b"{}");
}

#[test]
fn only_some_agents_have_it() {
    let computer = computer();
    let empty = Computer::new();
    for connector in all() {
        let id = connector.id();
        let has_it = CASES.iter().any(|case| case.id == id);
        assert_eq!(connector.can_be_unasked(&computer.machine), has_it, "{id}");
        // Only the program of Antigravity for the terminal keeps it in a file.
        let has_it = has_it && id != "antigravity";
        assert_eq!(connector.can_be_unasked(&empty.machine), has_it, "{id}");
        if !has_it {
            let with = connector.plan(&empty.machine, &unasked(nothing()), &Record::default());
            let without = connector.plan(&empty.machine, &nothing(), &Record::default());
            let (with, without) = (with.unwrap(), without.unwrap());
            assert_eq!(with.changes, without.changes, "{id}");
            assert_eq!(with.record, without.record, "{id}");
        }
    }
    assert!(!computer.agent(CUSTOM).can_be_unasked(&computer.machine));
}

/// `mcp__mytopus__*` would also allow everything of a connection with the name `mytopus__x`.
#[test]
fn no_other_connection_gets_the_permission() {
    let mut computer = computer();
    let mut wanted = unasked(nothing());
    let tool = crate::computer::wanted().tools.remove(0);
    let names = [
        "mytopus_",
        "mytopus__x",
        "Mytopus__x",
        "mytopus-x",
        "mytopus_x",
    ];
    wanted.tools = names
        .map(|name| Tool {
            name: name.into(),
            ..tool.clone()
        })
        .into();
    let notes = computer.connect("claude-code", &wanted);
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes.iter().all(|note| note.contains("only for Mytopus")));
    let record = computer.record("claude-code");
    assert_eq!(record.tools, ["mytopus", "mytopus-x", "mytopus_x"]);
}
