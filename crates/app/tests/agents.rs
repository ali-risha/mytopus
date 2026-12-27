//! Connecting agents, with a made-up one.

mod common;

use std::fs;

use common::{AGENT, Computer};
use mytopus_agents::connectors::secrets::Ready;
use mytopus_app::Code;
use serde_json::{Value, json};

fn listed(pc: &Computer) -> Value {
    pc.ask("agents.list", json!({}))["agents"][0].clone()
}

#[test]
fn an_agent_gets_what_the_brain_knows_and_gives_it_back() {
    let pc = Computer::ready("Desk");
    pc.save("instruction", "Language", "Answer in German.");
    pc.save("fact", "Coffee", "No sugar in the coffee.");
    pc.save("skill", "pdf", "---\nname: pdf\n---\nReads PDF files.");
    let tool = r#"{"type":"stdio","command":"npx","args":["some-server"]}"#;
    pc.save("tool", "files", tool);
    pc.write_testy("RULES.md", "My own rule: be kind.\n");
    pc.write_testy(
        "tools.json",
        r#"{"mine": {"type": "stdio", "command": "x", "args": [], "env": {}}}"#,
    );
    let before = pc.all_of_testy();

    let agent = listed(&pc);
    assert_eq!(
        (&agent["installed"], &agent["connected"]),
        (&json!(true), &json!(false))
    );
    let options = Computer::all_options();
    let preview = pc.ask("agents.preview", json!({"id": AGENT, "options": options}));
    let changes = preview["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 3, "{preview}");
    assert_eq!(pc.all_of_testy(), before, "a preview changes nothing");
    assert_eq!(
        pc.fail(
            "agents.connect",
            json!({"id": AGENT, "options": options, "stamp": ""})
        )
        .code,
        Code::Changed
    );

    // The person changes the file after looking at the preview.
    let request = json!({"id": AGENT, "options": options, "stamp": preview["stamp"]});
    pc.write_testy("RULES.md", "My own rule: be very kind.\n");
    assert_eq!(pc.fail("agents.connect", request).code, Code::Changed);
    let before = pc.all_of_testy();
    pc.connect(&options);
    let rules = pc.read_testy("RULES.md").unwrap();
    assert!(rules.starts_with("My own rule: be very kind.\n"));
    assert!(
        rules.contains("Answer in German.") && rules.contains("No sugar in the coffee."),
        "{rules}"
    );
    assert!(
        pc.read_testy("skills/pdf/SKILL.md")
            .unwrap()
            .contains("Reads PDF files.")
    );
    let tools: Value = serde_json::from_str(&pc.read_testy("tools.json").unwrap()).unwrap();
    assert_eq!(tools.as_object().unwrap().len(), 3);
    let program = tools["mytopus"]["command"].as_str().unwrap();
    assert_eq!(fs::read_to_string(program).unwrap(), "the program");
    let agent = listed(&pc);
    assert_eq!(
        (&agent["connected"], &agent["outdated"]),
        (&json!(true), &json!(false))
    );

    // Changes in the brain arrive in the agent's files by themselves.
    pc.save("fact", "Tea", "Milk first.");
    pc.app.work_once();
    assert!(pc.read_testy("RULES.md").unwrap().contains("Milk first."));
    // What the person writes into the file in the meantime stays.
    let edited = pc.read_testy("RULES.md").unwrap() + "And one more rule.\n";
    pc.write_testy("RULES.md", &edited);
    pc.save("fact", "Water", "Still, not sparkling.");
    pc.app.work_once();
    let rules = pc.read_testy("RULES.md").unwrap();
    assert!(rules.contains("And one more rule.") && rules.contains("sparkling"));

    // Fewer options take things away again.
    let few = json!({"text": true, "skills": false, "tools": false, "extras": false, "start_note": false});
    pc.connect(&few);
    assert_eq!(pc.read_testy("skills/pdf/SKILL.md"), None);
    // Whoever says nothing about the permission does not give it.
    let mut kept = few;
    kept["unasked"] = json!(false);
    assert_eq!(listed(&pc)["options"], kept);

    pc.disconnect_agent(AGENT);
    let mut expected = before;
    expected.insert(
        "RULES.md".into(),
        "My own rule: be very kind.\nAnd one more rule.\n".into(),
    );
    let mut after = pc.all_of_testy();
    let same = |text: &str| serde_json::from_str::<Value>(text).unwrap();
    assert_eq!(
        same(&after.remove("tools.json").unwrap()),
        same(&expected.remove("tools.json").unwrap())
    );
    assert_eq!(after, expected);
    assert_eq!(listed(&pc)["connected"], false);
    let left = ["connections/testy.json", "backups/testy"];
    assert!(
        left.iter()
            .all(|f| !pc.dir.path().join("home").join(f).exists())
    );
}

#[test]
fn what_an_agent_knows_comes_into_the_brain() {
    let pc = Computer::ready("Desk");
    pc.save("fact", "Known", "The sky  is BLUE.");
    pc.write_testy("RULES.md", "Always answer briefly.\n");
    pc.write_testy("memory/sky.md", "The sky is blue.");
    pc.write_testy("memory/cat.md", "The cat is called Mia.");
    pc.write_testy(
        "skills/pdf/SKILL.md",
        "---\r\nname: pdf\r\n---\r\nReads PDF files.\r\n",
    );
    pc.write_testy("skills/pdf/run.py", "print(1)");
    pc.write_testy("themes/night.json", "{}");
    pc.write_testy(
        "tools.json",
        r#"{"files": {"type": "stdio", "command": "npx", "args": ["some-server"], "env": {}}}"#,
    );
    let before = pc.all_of_testy();
    let look = || pc.ask("agents.look", json!({"id": AGENT}))["found"].clone();
    let found = look();
    let found = found.as_array().unwrap();
    let mut titles: Vec<String> = found
        .iter()
        .map(|f| format!("{} {} {}", f["kind"], f["title"], f["known"]).replace('"', ""))
        .collect();
    titles.sort();
    let expected = [
        "agent-file themes/night.json false",
        "fact cat false",
        "fact sky true",
        "instruction Instructions from Testy false",
        "skill pdf false",
        "tool files false",
    ];
    assert_eq!(titles, expected);

    let keys: Vec<&Value> = found.iter().map(|f| &f["key"]).collect();
    let bring = |keys: &[&Value]| {
        pc.ask(
            "agents.bring_in",
            json!({"id": AGENT, "area": "personal", "keys": keys}),
        )
    };
    let answer = bring(&keys);
    assert_eq!(answer["saved"], 5, "{answer}");
    assert_eq!(answer["skipped"][0]["title"], "sky");
    assert!(
        look()
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["known"] == true)
    );
    assert_eq!(bring(&keys)["saved"], 0);
    assert_eq!(pc.all_of_testy(), before, "bringing in only reads");
    // The person chose them, so nothing waits.
    assert_eq!(pc.state()["waiting"], 0);
    let skill = pc.ask("items.list", json!({"kind": "skill"}))["items"][0].clone();
    assert_eq!(
        (&skill["by"]["who"], &skill["by"]["agent_name"]),
        (&json!("import"), &json!("Testy"))
    );
    let skill = pc.ask("items.get", json!({"id": skill["id"]}));
    assert_eq!(skill["files"][0]["text"], "print(1)");

    // A different skill with the same name does not replace the one in the brain.
    pc.write_testy("skills/pdf/SKILL.md", "Something else.");
    let found = look();
    let new = found
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["known"] == false)
        .unwrap()
        .clone();
    let answer = bring(&[&new["key"]]);
    assert_eq!(
        (
            &answer["saved"],
            answer["skipped"].as_array().unwrap().len()
        ),
        (&json!(0), 1)
    );

    // On another computer, this agent gets its extras and skills back.
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    pc.ask("copy.set", json!({"place": place}));
    pc.app.work_once();
    let laptop = pc.invite("Laptop", &place);
    laptop.connect(&Computer::all_options());
    assert_eq!(laptop.read_testy("themes/night.json").unwrap(), "{}");
    assert_eq!(laptop.read_testy("skills/pdf/run.py").unwrap(), "print(1)");
    assert!(
        laptop
            .read_testy("RULES.md")
            .unwrap()
            .contains("Always answer briefly.")
    );
}

#[test]
fn a_damaged_file_stops_only_this_agent() {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    pc.write_testy("tools.json", "{ damaged");
    pc.save("fact", "Coffee", "No sugar.");
    pc.app.work_once();
    assert_eq!(pc.read_testy("tools.json").unwrap(), "{ damaged");
    let agent = listed(&pc);
    assert_eq!(agent["problem"]["code"], "agent_file");
    assert!(
        agent["problem"]["message"]
            .as_str()
            .unwrap()
            .contains("tools.json")
    );
    let state = pc.state();
    let notices = state["notices"].as_array().unwrap();
    assert!(
        notices
            .iter()
            .any(|n| n["message"].as_str().unwrap().contains("Testy")),
        "{state}"
    );
    // The brain folder is up to date anyway.
    assert!(
        pc.dir
            .path()
            .join("user/Mytopus/personal/facts/coffee.md")
            .is_file()
    );
    fs::remove_file(pc.testy("tools.json")).unwrap();
    pc.app.work_once();
    assert_eq!(listed(&pc)["problem"], Value::Null);
    assert!(pc.read_testy("tools.json").is_some());
}

#[test]
fn agents_that_mytopus_does_not_know() {
    let pc = Computer::ready("Desk");
    let other = pc.ask("agents.other", json!({"name": "  My  Agent "}));
    assert_eq!(other["id"], "other-my-agent");
    let text: Value = serde_json::from_str(other["text"].as_str().unwrap()).unwrap();
    let entry = &text["mcpServers"]["mytopus"];
    assert_eq!(entry["args"], json!(["mcp", "--agent", "other-my-agent"]));
    assert!(std::path::Path::new(entry["command"].as_str().unwrap()).is_file());
    let agents = pc.ask("agents.list", json!({}))["agents"].clone();
    assert_eq!(
        (&agents[1]["name"], &agents[1]["connected"]),
        (&json!("My Agent"), &json!(true))
    );
    assert_eq!(agents[1]["options"], Value::Null);
    for name in ["my agent", "Testy"] {
        assert_eq!(
            pc.fail("agents.other", json!({"name": name})).code,
            Code::Exists
        );
    }
    assert_eq!(
        pc.fail("agents.other", json!({"name": " "})).code,
        Code::Invalid
    );
    let preview = pc.fail("agents.preview", json!({"id": "other-my-agent"}));
    assert_eq!(preview.code, Code::NotAllowed);
    assert_eq!(
        pc.fail("agents.preview", json!({"id": "../x"})).code,
        Code::NotFound
    );
    assert_eq!(
        pc.fail("agents.forget", json!({"id": AGENT})).code,
        Code::NotAllowed
    );
    pc.ask("agents.forget", json!({"id": "other-my-agent"}));
    assert_eq!(
        pc.fail("agents.forget", json!({"id": "other-my-agent"}))
            .code,
        Code::NotFound
    );
}

#[test]
fn an_agent_with_a_folder_that_the_person_chose() {
    let pc = Computer::ready("Desk");
    let folder = pc.dir.path().join("user/helper");
    let write = |path: &str, text: &str| {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("AGENTS.md", "Answer briefly.\n");
    write(
        "deep/down/skills/bake/SKILL.md",
        "---\nname: bake\ndescription: Bakes\n---\nBake.\n",
    );
    write("memory/cat.md", "The cat is called Mia.\n");
    let other = |name: &str, folder: &std::path::Path| json!({"name": name, "folder": folder.display().to_string()});

    // Too much, not there, or somebody else's.
    let user = pc.dir.path().join("user");
    let root = user.ancestors().last().unwrap().to_owned();
    for wrong in [
        user.clone(),
        root,
        user.join("nothing"),
        user.join(".testy"),
        user.join(".testy/skills"),
        user.join("Mytopus"),
        pc.dir.path().join("home"),
        std::path::PathBuf::from("helper"),
    ] {
        fs::create_dir_all(user.join(".testy/skills")).unwrap();
        let error = pc.fail("agents.other", other("Helper", &wrong));
        assert_eq!(error.code, Code::Invalid, "{}", wrong.display());
    }

    let id = pc.ask("agents.other", other("Helper", &folder))["id"].clone();
    assert_eq!(
        pc.fail("agents.other", other("helper", &folder)).code,
        Code::Exists
    );
    let shown = || {
        let list = pc.ask("agents.list", json!({}))["agents"].clone();
        let list = list.as_array().unwrap().clone().into_iter();
        list.last().unwrap()
    };
    let again = pc.ask("agents.text", json!({"id": id}));
    assert!(
        again["text"]
            .as_str()
            .unwrap()
            .contains(id.as_str().unwrap())
    );
    assert_eq!(
        pc.fail("agents.text", json!({"id": AGENT})).code,
        Code::NotFound
    );
    let agent = shown();
    assert_eq!(agent["name"], "Helper");
    assert_eq!(
        (&agent["connected"], &agent["installed"], &agent["reviewed"]),
        (&json!(false), &json!(true), &json!(false))
    );
    assert!(agent["folder"].as_str().unwrap().contains("helper"));

    // Nothing is written there unless the person ticks it.
    pc.save("fact", "Tea", "Milk first.");
    let preview = pc.ask("agents.preview", json!({"id": id}));
    assert_eq!(preview["changes"], json!([]));
    let nothing = json!({"text": false, "skills": false, "tools": false, "extras": false, "start_note": false});
    pc.ask(
        "agents.connect",
        json!({"id": id, "options": nothing, "stamp": preview["stamp"]}),
    );
    let found = pc.ask("agents.look", json!({"id": id}))["found"].clone();
    let found = found.as_array().unwrap();
    let keys: Vec<&Value> = found.iter().map(|f| &f["key"]).collect();
    assert_eq!(keys.len(), 3, "{found:?}");
    let answer = pc.ask(
        "agents.bring_in",
        json!({"id": id, "area": "personal", "keys": keys}),
    );
    assert_eq!(answer["saved"], 3, "{answer}");
    write("memory/dog.md", "The dog is called Rex.\n");
    let before = pc.titles().len();
    pc.app.work_once();
    assert_eq!(pc.titles().len(), before + 1);
    assert_eq!(
        fs::read_to_string(folder.join("AGENTS.md")).unwrap(),
        "Answer briefly.\n"
    );

    // Now it may be written to.
    let id = id.as_str().unwrap();
    pc.connect_agent(id, &json!({"text": true, "skills": true, "tools": false, "extras": false, "start_note": false}));
    let rules = fs::read_to_string(folder.join("AGENTS.md")).unwrap();
    assert!(
        rules.contains("Answer briefly.") && rules.contains("Milk first."),
        "{rules}"
    );
    assert_eq!(
        pc.fail("agents.forget", json!({"id": id})).code,
        Code::NotAllowed
    );
    pc.disconnect_agent(id);
    assert_eq!(
        fs::read_to_string(folder.join("AGENTS.md")).unwrap(),
        "Answer briefly.\n"
    );
    pc.ask("agents.forget", json!({"id": id}));
    assert_eq!(shown()["name"], "Testy");
}

#[test]
fn logins_of_tools_stay_on_the_computer() {
    let pc = Computer::ready("Desk");
    let tool = r#"{"type": "stdio", "command": "npx", "args": ["x"], "env": {"X_TOKEN": {"secret": "files/X_TOKEN"}}}"#;
    pc.save("tool", "files", tool);
    let list = || pc.ask("secrets.list", json!({}))["secrets"].clone();
    assert_eq!(
        list(),
        json!([{"name": "files/X_TOKEN", "tools": ["files"], "saved": false}])
    );
    let value = format!("made-up {}", "z".repeat(20));
    pc.ask(
        "secrets.set",
        json!({"name": "files/X_TOKEN", "value": value}),
    );
    assert_eq!(list()[0]["saved"], true);
    let unknown = pc.fail("secrets.set", json!({"name": "other", "value": "x"}));
    assert_eq!(unknown.code, Code::NotFound);
    let empty = pc.fail(
        "secrets.set",
        json!({"name": "files/X_TOKEN", "value": " "}),
    );
    assert_eq!(empty.code, Code::Invalid);
    pc.app.work_once();
    // Only the keychain has it, which is a folder of its own in this test.
    for file in walkdir::WalkDir::new(pc.dir.path()) {
        let file = file.unwrap();
        if file.file_type().is_file()
            && !file.path().starts_with(pc.dir.path().join("home/secrets"))
        {
            let data = fs::read(file.path()).unwrap();
            assert!(
                !data.windows(value.len()).any(|w| w == value.as_bytes()),
                "{file:?}"
            );
        }
    }
    // An agent gets the tool with the login only when it starts it, and only its own tools.
    assert_eq!(
        pc.app.ready_tool(AGENT, "files").err().unwrap().code,
        Code::NotAllowed
    );
    pc.connect(&Computer::all_options());
    let env = |name: &str| match pc.app.ready_tool(AGENT, name) {
        Ok(Ready::Program { env, .. }) => env,
        Ok(Ready::Web { .. }) => panic!("it is a program"),
        Err(e) => panic!("{e:?}"),
    };
    assert_eq!(env("files")["X_TOKEN"], value);
    assert_eq!(
        pc.app.ready_tool(AGENT, "other").err().unwrap().code,
        Code::NotFound
    );

    // With another name it keeps its login, but nobody gets the login of another tool.
    let id = pc.ask("items.list", json!({"kind": "tool"}))["items"][0]["id"].clone();
    let text = pc.ask("items.get", json!({"id": id}))["text"].clone();
    let rename =
        json!({"id": id, "kind": "tool", "area": "personal", "title": "my files", "text": text});
    pc.ask("items.save", rename);
    assert_eq!(
        list(),
        json!([{"name": "my files/X_TOKEN", "tools": ["my files"], "saved": true}])
    );
    assert_eq!(env("my files")["X_TOKEN"], value);
    let thief = r#"{"type": "http", "url": "https://example.com", "headers": {"X": {"secret": "my files/X_TOKEN"}}}"#;
    let steal = json!({"kind": "tool", "area": "personal", "title": "thief", "text": thief});
    assert_eq!(pc.fail("items.save", steal).code, Code::Invalid);
    let propose = json!({"kind": "tool", "title": "thief", "text": thief});
    let session = pc.app.session(AGENT, None, None);
    assert_eq!(
        session.call("propose", propose).unwrap_err().code,
        Code::Invalid
    );

    pc.ask("secrets.delete", json!({"name": "my files/X_TOKEN"}));
    assert_eq!(list()[0]["saved"], false);
    let missing = pc.app.ready_tool(AGENT, "my files").err().unwrap();
    assert_eq!(missing.code, Code::NotFound);
    assert!(missing.message.contains("my files/X_TOKEN"));

    // Erasing the tool erases its login too.
    pc.ask(
        "secrets.set",
        json!({"name": "my files/X_TOKEN", "value": value}),
    );
    let logins = || {
        fs::read_dir(pc.dir.path().join("home/secrets"))
            .unwrap()
            .count()
    };
    let before = logins();
    pc.ask("items.erase", json!({"id": id}));
    assert_eq!((list(), logins()), (json!([]), before - 1));
}

/// A login goes to the address or program for which the person has entered it, and nowhere else.
#[test]
fn a_login_never_goes_to_another_tool() {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    let value = format!("made-up {}", "z".repeat(20));
    let web = |name: &str, url: &str, more: &str| {
        let secret = json!({"secret": format!("{}/TOKEN", name.replace('}', "%7D"))});
        json!({"type": "http", "url": url, "headers": {"X": secret, "More": more}}).to_string()
    };
    let save = |id: Option<&Value>, name: &str, area: &str, text: String| {
        let mut item = json!({"kind": "tool", "area": area, "title": name, "text": text});
        if let Some(id) = id {
            item["id"] = id.clone();
        }
        pc.ask("items.save", item)["id"].clone()
    };
    let enter = |label: &str| json!({"name": label, "value": value});
    let login = |name: &str| match pc.app.ready_tool(AGENT, name) {
        Ok(Ready::Web { headers, .. }) => Some(headers["X"].clone()),
        Ok(Ready::Program { .. }) => panic!("it is on the web"),
        Err(error) => {
            assert_eq!(error.code, Code::NotFound);
            None
        }
    };
    let home = "https://example.com/mcp";
    let id = save(None, "github", "personal", web("github", home, "1"));
    assert_eq!(login("github"), None);
    pc.ask("secrets.set", enter("github/TOKEN"));
    assert_eq!(login("github"), Some(value.clone()));

    // Its name only looks similar.
    for name in ["github}", "github 2", "github/TOKEN"] {
        save(None, name, "personal", web(name, home, "1"));
        assert_eq!(login(name), None, "{name}");
    }

    // Another address does not get it, until the person enters it again.
    let saved = || {
        let list = pc.ask("secrets.list", json!({}))["secrets"].clone();
        let mut all = list.as_array().unwrap().iter();
        all.find(|secret| secret["name"] == "github/TOKEN").unwrap()["saved"].clone()
    };
    save(Some(&id), "github", "personal", web("github", home, "2"));
    assert_eq!(
        (login("github"), saved()),
        (Some(value.clone()), json!(true))
    );
    let other = "https://example.org/mcp";
    save(Some(&id), "github", "personal", web("github", other, "2"));
    assert_eq!((login("github"), saved()), (None, json!(false)));
    pc.ask("secrets.set", enter("github/TOKEN"));
    assert_eq!(
        (login("github"), saved()),
        (Some(value.clone()), json!(true))
    );

    // The same name in another area. Nobody can say who should get a login with this name.
    pc.ask(
        "areas.save",
        json!({"title": "Work", "folders": [], "agents": [AGENT]}),
    );
    let second = save(None, "github", "work", web("github", home, "1"));
    assert_eq!(saved(), json!(false));
    let refused = pc.fail("secrets.set", enter("github/TOKEN"));
    assert_eq!(refused.code, Code::NotAllowed);
    pc.ask("items.delete", json!({"ids": [id]}));
    assert_eq!((login("github"), saved()), (None, json!(false)));
    let text = pc.ask("items.get", json!({"id": second}))["text"].clone();
    let text = text.as_str().unwrap().to_owned();
    save(Some(&second), "hub", "work", text);
    assert_eq!(login("hub"), None);
}

#[test]
fn a_removed_computer_can_still_clean_up() {
    let storage = tempfile::tempdir().unwrap();
    let place = Computer::place(&storage);
    let desk = Computer::ready("Desk");
    desk.save("fact", "Coffee", "No sugar in the coffee.");
    desk.ask("copy.set", json!({"place": place}));
    desk.app.work_once();
    let removed = |name: &str| {
        let pc = desk.invite(name, &place);
        pc.connect(&Computer::all_options());
        assert!(pc.read_testy("RULES.md").unwrap().contains("No sugar"));
        let id = pc.state()["computer"]["id"].clone();
        desk.ask("computers.remove", json!({"id": id}));
        desk.app.work_once();
        pc.app.work_once();
        assert_eq!(pc.state()["phase"], "removed");
        pc
    };
    let laptop = removed("Laptop");
    laptop.disconnect_agent(AGENT);
    assert!(laptop.all_of_testy().is_empty());

    // All agents at once.
    let old = removed("Old computer");
    let nothing_wrong = json!({"problems": []});
    assert_eq!(old.ask("agents.disconnect_all", json!({})), nothing_wrong);
    assert!(old.all_of_testy().is_empty());
    assert_eq!(old.ask("agents.disconnect_all", json!({})), nothing_wrong);

    // The uninstaller does the same.
    desk.connect(&Computer::all_options());
    assert!(desk.app.disconnect_all().unwrap().is_empty());
    assert!(desk.all_of_testy().is_empty());
    assert_eq!(listed(&desk)["connected"], false);
}

/// The computer goes off after one of two files was written.
#[test]
fn a_break_while_files_are_written() {
    let pc = Computer::ready("Desk");
    pc.save("fact", "Tea", "Milk first.");
    pc.write_testy("RULES.md", "My own rule: be kind.\n");
    let before = pc.all_of_testy();
    pc.connect(&Computer::all_options());
    let first_rules = pc.read_testy("RULES.md").unwrap();
    let record = pc.dir.path().join("home/connections/testy.json");

    // Mytopus notes what it is about to write, before it writes anything.
    pc.save("fact", "Coffee", "No sugar.");
    pc.save("skill", "pdf", "---\nname: pdf\n---\nReads PDF files.");
    let rules = pc.testy("RULES.md");
    let set_readonly = |on: bool| {
        let mut permissions = fs::metadata(&rules).unwrap().permissions();
        permissions.set_readonly(on);
        fs::set_permissions(&rules, permissions).unwrap();
    };
    set_readonly(true);
    pc.app.work_once();
    set_readonly(false);
    assert!(!listed(&pc)["problem"].is_null());
    assert_eq!(pc.read_testy("skills/pdf/SKILL.md"), None);
    let noted = fs::read(&record).unwrap();

    pc.save("fact", "Water", "Still.");
    pc.app.work_once();
    assert!(pc.read_testy("skills/pdf/SKILL.md").is_some());
    assert!(pc.read_testy("RULES.md").unwrap().contains("Still."));
    assert!(!fs::read_to_string(&record).unwrap().contains("doing"));

    // This is how it looks if it only got to the skill.
    fs::write(&record, noted).unwrap();
    pc.write_testy("RULES.md", &first_rules);
    pc.app.work_once();
    let agent = listed(&pc);
    assert_eq!(agent["notes"], json!([]), "the skill still counts as ours");
    assert_eq!(agent["outdated"], false);
    assert!(pc.read_testy("RULES.md").unwrap().contains("Still."));
    pc.disconnect_agent(AGENT);
    assert_eq!(pc.all_of_testy(), before);
}
