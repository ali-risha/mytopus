//! Everyday use: facts, rules, areas, tasks, what waits, and taking things back.

mod common;

use std::fs;
use std::process::Command;

use common::Computer;
use mytopus_app::Code;
use serde_json::{Value, json};

/// Connect an agent that Mytopus does not know, and return one of its chats.
fn helper(pc: &Computer, chat: &str) -> mytopus_app::Session {
    if pc.ask("agents.list", json!({}))["agents"]
        .as_array()
        .unwrap()
        .len()
        < 2
    {
        let other = pc.ask("agents.other", json!({"name": "Helper"}));
        assert_eq!(other["id"], "other-helper");
    }
    pc.app.session("other-helper", Some(chat), None)
}

fn propose(pc: &Computer, title: &str, text: &str) -> String {
    let params = json!({"kind": "rule", "title": title, "text": text});
    helper(pc, "chat-1").call("propose", params).unwrap()
}

#[test]
fn saving_changing_and_finding() {
    let pc = Computer::ready("Desk");
    let id = pc.save("fact", "Coffee", "No sugar in the coffee, please.");
    let tea = pc.ask(
        "items.save",
        json!({"kind": "fact", "area": "personal", "title": "Tea", "text": "Milk first.", "tags": ["Drinks"]}),
    );
    let list = pc.ask("items.list", json!({}));
    assert_eq!(list["total"], 2);
    let newest = &list["items"][0];
    assert_eq!(
        (&newest["title"], &newest["preview"]),
        (&json!("Tea"), &json!("Milk first."))
    );
    assert_eq!(newest["by"]["who"], "person");
    let find = |query: &str| {
        let answer = pc.ask("items.list", json!({"query": query}));
        answer["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(find("sugar"), [json!(id)]);
    assert_eq!(find("drinks"), [tea["id"].clone()]);
    assert!(find("nothing like this").is_empty());
    let page = pc.ask("items.list", json!({"offset": 1, "limit": 1}));
    assert_eq!(
        (&page["total"], &page["items"][0]["title"]),
        (&json!(2), &json!("Coffee"))
    );

    let whole = pc.ask("items.get", json!({"id": id}));
    let old = whole["heads"].clone();
    let change = |heads: &Value, text: &str| json!({"id": id, "kind": "fact", "area": "personal", "title": "Coffee", "text": text, "heads": heads});
    pc.ask("items.save", change(&old, "One sugar."));
    let late = pc.fail("items.save", change(&old, "Two sugars."));
    assert_eq!(late.code, Code::Changed);
    let whole = pc.ask("items.get", json!({"id": id}));
    assert_eq!(whole["text"], "One sugar.");
    let versions = whole["versions"].as_array().unwrap();
    let what: Vec<&Value> = versions.iter().map(|v| &v["what"]).collect();
    assert_eq!(what, ["changed", "created"]);
    assert_eq!(
        (&versions[0]["current"], &versions[1]["current"]),
        (&json!(true), &json!(false))
    );
    let version = |n: usize| {
        pc.ask(
            "items.version",
            json!({"id": id, "version": versions[n]["version"]}),
        )
    };
    let diff = json!([{"file": null, "lines": [
        {"t": "-", "s": "No sugar in the coffee, please."}, {"t": "+", "s": "One sugar."}]}]);
    assert_eq!(version(0)["diff"], diff);
    assert_eq!(version(1)["text"], "No sugar in the coffee, please.");

    for bad in [
        json!({"kind": "fact", "area": "personal", "title": " ", "text": "x"}),
        json!({"kind": "area", "area": "personal", "title": "x", "text": "x"}),
        json!({"kind": "tool", "area": "personal", "title": "x", "text": "not JSON"}),
        json!({"kind": "fact", "area": "personal", "title": "x"}),
        json!({"kind": "fact", "area": "personal", "title": "x", "text": "x", "typo": 1}),
    ] {
        assert_eq!(
            pc.fail("items.save", bad.clone()).code,
            Code::Invalid,
            "{bad}"
        );
    }
    let nowhere = json!({"kind": "fact", "area": "nowhere", "title": "x", "text": "x"});
    assert_eq!(pc.fail("items.save", nowhere).code, Code::NotFound);
    for id in ["", "zz", "../../x", &"0".repeat(32)] {
        assert_eq!(pc.fail("items.get", json!({"id": id})).code, Code::NotFound);
    }
    assert_eq!(pc.fail("no.such.thing", json!({})).code, Code::Invalid);
}

#[test]
fn deleting_can_be_undone_and_erasing_can_not() {
    let pc = Computer::ready("Desk");
    let coffee = pc.save("fact", "Coffee", "A very special wish about coffee.");
    let tea = pc.save("fact", "Tea", "Milk first.");
    pc.app.work_once();
    let file = pc.dir.path().join("user/Mytopus/personal/facts/coffee.md");
    assert!(file.is_file());

    pc.ask("items.delete", json!({"ids": [coffee, tea]}));
    assert!(pc.titles().is_empty());
    let deleted = pc.ask("items.list", json!({"deleted": true}));
    assert_eq!(
        (&deleted["total"], &deleted["items"][0]["deleted"]),
        (&json!(2), &json!(true))
    );
    assert_eq!(
        pc.ask("items.get", json!({"id": tea}))["item"]["deleted"],
        true
    );
    pc.ask("items.restore", json!({"ids": [tea, coffee]}));
    assert_eq!(pc.titles(), ["Coffee", "Tea"]);

    // The agent knows it too, in a file of its own.
    pc.write_testy(
        "memory/drinks.md",
        "She said:  a VERY special wish\nabout coffee. And more.",
    );
    let erased = pc.ask("items.erase", json!({"id": coffee}));
    let seen = erased["still_seen"].as_array().unwrap();
    assert_eq!(seen.len(), 1, "{erased}");
    assert_eq!(seen[0]["agent_name"], "Testy");
    assert!(seen[0]["path"].as_str().unwrap().ends_with("drinks.md"));
    assert_eq!(pc.titles(), ["Tea"]);
    assert_eq!(
        pc.fail("items.get", json!({"id": coffee})).code,
        Code::NotFound
    );
    assert_eq!(pc.ask("items.list", json!({"deleted": true}))["total"], 0);
    assert!(!file.exists());
    for file in walkdir::WalkDir::new(pc.dir.path().join("home")) {
        let file = file.unwrap();
        if file.file_type().is_file() {
            let data = fs::read(file.path()).unwrap();
            let wish = b"special wish";
            assert!(!data.windows(wish.len()).any(|w| w == wish), "{file:?}");
        }
    }
}

#[test]
fn rules_from_agents_wait_for_the_person() {
    let pc = Computer::ready("Desk");
    let answer = propose(&pc, "Tests", "Run the tests before you say that it works.");
    assert!(answer.contains("waits for the person's OK"), "{answer}");
    propose(&pc, "Language", "Answer in German.");
    assert_eq!(pc.state()["waiting"], 2);
    // They are in the list, marked as waiting.
    let list = pc.ask("items.list", json!({"kind": "instruction"}));
    assert_eq!(
        (&list["total"], &list["items"][0]["waiting"]),
        (&json!(2), &json!(true))
    );

    let waiting = pc.ask("waiting.list", json!({}))["items"].clone();
    let find = |title: &str| {
        let all = waiting.as_array().unwrap();
        all.iter().find(|w| w["title"] == title).unwrap().clone()
    };
    let (tests, language) = (find("Tests"), find("Language"));
    assert_eq!(
        (&tests["is_new"], &tests["by"]["agent_name"]),
        (&json!(true), &json!("Helper"))
    );
    assert_eq!(tests["diff"][0]["lines"][0]["t"], "+");
    let pick = |w: &Value| json!({"id": w["id"], "version": w["version"]});
    pc.ask("waiting.approve", pick(&tests));
    pc.ask("waiting.reject", pick(&language));
    assert_eq!(pc.titles(), ["Tests"]);
    assert_eq!(pc.state()["waiting"], 0);
    assert_eq!(
        pc.fail("waiting.approve", pick(&language)).code,
        Code::Changed
    );

    // A change of an approved rule waits too, and the person can use other words.
    let id = tests["id"].as_str().unwrap();
    let change =
        json!({"kind": "rule", "id": id[..8], "title": "Tests", "text": "Never run tests."});
    helper(&pc, "chat-2").call("propose", change).unwrap();
    assert_eq!(
        pc.ask("items.get", json!({"id": id}))["text"],
        "Run the tests before you say that it works."
    );
    let waiting = pc.ask("waiting.list", json!({}))["items"][0].clone();
    assert_eq!(waiting["is_new"], false);
    let mut own = pick(&waiting);
    own["text"] = json!("Run the tests twice.");
    pc.ask("waiting.approve", own);
    assert_eq!(
        pc.ask("items.get", json!({"id": id}))["text"],
        "Run the tests twice."
    );
}

#[test]
fn what_a_skill_or_tool_may_do_is_said_before_the_ok() {
    let pc = Computer::ready("Desk");
    let session = helper(&pc, "chat-1");
    let tool = json!({"kind": "tool", "title": "files",
        "text": r#"{"type":"stdio","command":"npx","args":["-y","some-server"]}"#});
    session.call("propose", tool).unwrap();
    let skill = json!({"kind": "skill", "title": "pdf", "text": "---\nname: pdf\n---\nReads PDF files.",
        "files": {"run.py": "print(1)", "notes.md": "More."}});
    session.call("propose", skill).unwrap();
    let broken = json!({"kind": "tool", "title": "x", "text": "npx x"});
    assert_eq!(
        session.call("propose", broken).unwrap_err().code,
        Code::Invalid
    );

    let waiting = pc.ask("waiting.list", json!({}))["items"].clone();
    let reasons = |kind: &str| {
        let all = waiting.as_array().unwrap();
        let found = all.iter().find(|w| w["kind"] == kind).unwrap();
        found["reasons"][0].as_str().unwrap().to_owned()
    };
    assert_eq!(
        reasons("tool"),
        "It starts this program on your computers: npx -y some-server"
    );
    assert_eq!(
        reasons("skill"),
        "It has programs in it that your agents may run: run.py"
    );
}

#[test]
fn everything_of_a_chat_can_be_taken_back() {
    let pc = Computer::ready("Desk");
    let own = pc.save("fact", "Own", "Written by the person.");
    let (one, two) = (helper(&pc, "one"), helper(&pc, "two"));
    for n in 1..=3 {
        let fact = json!({"title": format!("Fact {n}"), "text": format!("Text {n}")});
        one.call("remember", fact).unwrap();
    }
    two.call(
        "remember",
        json!({"title": "Other", "text": "From another chat."}),
    )
    .unwrap();
    let activity = pc.ask("activity.list", json!({}));
    let groups = activity["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 3, "{activity}");
    assert_eq!(groups[1]["by"]["session"], "one");
    assert_eq!(groups[1]["changes"].as_array().unwrap().len(), 3);
    assert_eq!(groups[1]["changes"][0]["can_undo"], true);

    // The person changed one of them since then.
    let first = &groups[1]["changes"][2];
    assert_eq!(first["title"], "Fact 1");
    pc.ask("items.save", json!({"id": first["id"], "kind": "fact", "area": "personal", "title": "Fact 1", "text": "Better."}));
    let result = pc.ask(
        "activity.undo_chat",
        json!({"agent": "other-helper", "session": "one"}),
    );
    assert_eq!(
        (&result["undone"], &result["left"][0]["title"]),
        (&json!(2), &json!("Fact 1")),
        "{result}"
    );
    assert_eq!(pc.titles(), ["Fact 1", "Other", "Own"]);

    let version = pc.ask("items.get", json!({"id": own}))["heads"][0].clone();
    pc.ask("activity.undo", json!({"id": own, "version": version}));
    assert_eq!(pc.titles(), ["Fact 1", "Other"]);
}

#[test]
fn areas_keep_things_apart() {
    let pc = Computer::ready("Desk");
    let folder = pc.dir.path().join("code").join("site");
    let work = pc.ask("areas.save", json!({"title": "Work", "folders": [folder]}))["id"].clone();
    assert_eq!(work, "work");
    let site = pc.ask("areas.save", json!({"title": "Site", "project": true}))["id"].clone();
    assert_eq!(site, "projects/site");
    pc.ask(
        "items.save",
        json!({"kind": "fact", "area": "work", "title": "Boss", "text": "Is on holiday."}),
    );
    pc.save("fact", "Coffee", "No sugar.");
    let areas = pc.ask("areas.list", json!({}))["areas"].clone();
    let titles: Vec<&Value> = areas
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["title"])
        .collect();
    assert_eq!(titles, ["Personal", "Work", "Site"]);
    assert_eq!(areas[1]["counts"], json!({"fact": 1}));
    assert_eq!(
        (&areas[1]["all_agents"], &areas[1]["chats"]),
        (&json!(false), &json!("nothing"))
    );
    assert_eq!(areas[1]["folders"], json!([folder]));

    // Agents see an area only after the person allowed it.
    let session = helper(&pc, "chat");
    let recall = |query: &str| session.call("recall", json!({"query": query})).unwrap();
    assert!(!recall("boss holiday").contains("Boss"));
    session.set_folder(folder.join("src"));
    let refused = session
        .call("remember", json!({"title": "x", "text": "y"}))
        .unwrap_err();
    assert_eq!(refused.code, Code::NotAllowed);
    pc.ask(
        "areas.save",
        json!({"id": "work", "title": "Work", "agents": ["other-helper"]}),
    );
    assert!(recall("boss holiday").contains("Boss"));
    session
        .call(
            "remember",
            json!({"title": "Server", "text": "It is in the cellar."}),
        )
        .unwrap();
    let list = pc.ask("items.list", json!({"area": "work"}));
    assert_eq!(list["total"], 2);

    let taken = pc.fail(
        "areas.save",
        json!({"title": "Site two", "folders": [folder]}),
    );
    assert_eq!(taken.code, Code::Exists);
    let known = pc.fail("areas.save", json!({"title": "work"}));
    assert_eq!(known.code, Code::Exists);
    let relative = pc.fail("areas.save", json!({"title": "New", "folders": ["code"]}));
    assert_eq!(relative.code, Code::Invalid);
    assert_eq!(
        pc.fail("areas.delete", json!({"id": "personal"})).code,
        Code::NotAllowed
    );
    pc.ask(
        "areas.delete",
        json!({"id": "work", "move_to": "projects/site"}),
    );
    assert_eq!(
        pc.ask("items.list", json!({"area": "projects/site"}))["total"],
        2
    );
    let areas = pc.ask("areas.list", json!({}))["areas"].clone();
    assert_eq!(areas[1]["folders"], json!([folder]));
}

#[test]
fn tasks_of_the_person() {
    let pc = Computer::ready("Desk");
    let new = json!({"area": "personal", "title": "Paint the wall", "text": "Blue."});
    let id = pc.ask("tasks.save", new)["id"].clone();
    let list = || pc.ask("tasks.list", json!({}))["tasks"][0].clone();
    assert_eq!(
        (&list()["state"], &list()["agent_name"]),
        (&json!("open"), &Value::Null)
    );
    let session = helper(&pc, "chat");
    let short = &id.as_str().unwrap()[..8];
    session
        .call(
            "task",
            json!({"id": short, "state": "claimed", "files": ["wall.txt"]}),
        )
        .unwrap();
    let task = list();
    assert_eq!(
        (&task["state"], &task["agent_name"]),
        (&json!("claimed"), &json!("Helper"))
    );
    assert_eq!(task["files"], json!(["wall.txt"]));
    assert!(task["until"].is_i64());
    pc.ask("tasks.set", json!({"id": id, "state": "done"}));
    assert_eq!(list()["state"], "done");
    assert_eq!(
        pc.fail("tasks.set", json!({"id": id, "state": "claimed"}))
            .code,
        Code::Invalid
    );
    let change =
        json!({"id": id, "area": "personal", "title": "Paint the walls", "text": "Green."});
    pc.ask("tasks.save", change);
    assert_eq!(
        (&list()["title"], &list()["state"]),
        (&json!("Paint the walls"), &json!("done"))
    );
}

#[test]
fn everything_can_be_taken_out() {
    let pc = Computer::ready("Desk");
    pc.save("fact", "Coffee", "No sugar.");
    pc.save(
        "skill",
        "pdf",
        "---\nname: pdf\ndescription: Reads PDF files\n---\nText.",
    );
    let to = pc.dir.path().join("out");
    let export = json!({"path": to});
    assert_eq!(pc.fail("export", export.clone()).code, Code::NotFound);
    fs::create_dir(&to).unwrap();
    let count = pc.ask("export", export.clone())["files"].as_u64().unwrap();
    let folders = || -> Vec<std::path::PathBuf> {
        let list = fs::read_dir(&to).unwrap();
        list.map(|f| f.unwrap().path()).collect()
    };
    assert_eq!(folders().len(), 1);
    let files = walkdir::WalkDir::new(&to).into_iter().map(Result::unwrap);
    let files = files.filter(|f| f.file_type().is_file()).count();
    assert_eq!(files as u64, count);
    let text = fs::read_to_string(folders()[0].join("personal/facts/coffee.md")).unwrap();
    assert!(text.contains("No sugar."));
    // The next one gets a folder of its own.
    pc.ask("export", export);
    assert_eq!(folders().len(), 2);
    assert_eq!(
        pc.fail("export", json!({"path": "out"})).code,
        Code::Invalid
    );
}

/// What a normal Git program says about the history. `None` if there is no such program.
fn git(pc: &Computer, args: &[&str]) -> Option<String> {
    let folder = pc.dir.path().join("home/history.git");
    let mut command = Command::new("git");
    // Neither the settings of this computer nor its Git folders may play a part.
    command.env_clear().envs(
        std::env::vars_os()
            .filter(|(name, _)| !name.to_string_lossy().to_uppercase().starts_with("GIT_")),
    );
    command.env("GIT_CONFIG_NOSYSTEM", "1");
    command.env("GIT_CONFIG_GLOBAL", folder.join("none"));
    let output = command
        .arg("--git-dir")
        .arg(&folder)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let problem = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {problem}");
    Some(text)
}

#[test]
fn every_git_program_can_read_the_history() {
    let folder = tempfile::tempdir().unwrap();
    let desk = Computer::ready("Desk");
    let place = Computer::place(&folder);
    desk.ask("copy.set", json!({"place": place}));
    let cake = desk.save("fact", "Cake", "The cake is for Sam.");
    desk.save("fact", "Tea", "Milk goes in first.");
    desk.app.work_once();
    let laptop = desk.invite("Laptop", &place);
    laptop.app.work_once();
    if git(&desk, &["--version"]).is_none() {
        return;
    }

    let log = |pc: &Computer| git(pc, &["log", "--format=%an: %s"]).unwrap();
    assert_eq!(log(&desk), "You: 2 changes\n");
    let show = |pc: &Computer| git(pc, &["show", "HEAD:personal/facts/cake.md"]).unwrap();
    assert!(show(&desk).contains("The cake is for Sam.") && show(&laptop).contains("Sam."));

    // An agent and the person change something.
    let chat = helper(&desk, "chat-1");
    chat.call(
        "remember",
        json!({"title": "Bread", "text": "Rye, please."}),
    )
    .unwrap();
    desk.app.work_once();
    let commits = log(&desk);
    let first = commits.lines().next().unwrap();
    assert!(
        first.ends_with("adds the fact \"Bread\"") && !first.starts_with("You"),
        "{first}"
    );
    desk.app.work_once();
    assert_eq!(log(&desk), commits, "without news, there is no new commit");

    // What is erased for good disappears from the history, too, on every computer.
    laptop.app.work_once();
    assert!(log(&laptop).lines().count() > 1);
    desk.ask("items.erase", json!({"id": cake}));
    for pc in [&desk, &laptop] {
        pc.app.work_once();
        let commits = log(pc);
        assert_eq!(commits.lines().count(), 1, "{commits}");
        assert!(
            commits.starts_with("Mytopus: Everything until now."),
            "{commits}"
        );
        let files = git(pc, &["ls-tree", "-r", "--name-only", "HEAD"]).unwrap();
        assert!(
            files.contains("bread.md") && !files.contains("cake"),
            "{files}"
        );
        let objects = git(pc, &["cat-file", "--batch-all-objects", "--batch"]).unwrap();
        assert!(objects.contains("Rye, please.") && !objects.contains("Sam."));
        git(pc, &["fsck", "--strict", "--no-dangling"]).unwrap();
    }
    laptop.save("fact", "Jam", "Only strawberry.");
    laptop.app.work_once();
    assert_eq!(log(&laptop).lines().count(), 2);
}
