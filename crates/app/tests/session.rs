//! What agents can do with their tools, and how they work together.

mod common;

use common::{AGENT, Computer};
use mytopus_app::{Code, Session};
use serde_json::{Value, json};

fn call(session: &Session, tool: &str, params: Value) -> String {
    match session.call(tool, params) {
        Ok(text) => text,
        Err(e) => panic!("{tool}: {e:?}"),
    }
}

/// The id at the beginning of an answer such as "Saved as [1234abcd].".
fn id_in(text: &str) -> String {
    let (_, rest) = text
        .split_once('[')
        .unwrap_or_else(|| panic!("no id in {text}"));
    rest.split_once(']').unwrap().0.to_owned()
}

/// Two agents that share a brain on one computer.
fn two_agents(pc: &Computer) -> (Session, Session) {
    pc.connect(&Computer::all_options());
    pc.ask("agents.other", json!({"name": "Helper"}));
    let testy = pc.app.session(AGENT, Some("one"), None);
    (testy, pc.app.session("other-helper", Some("two"), None))
}

#[test]
fn only_connected_agents_get_anything() {
    let pc = Computer::new();
    let early = pc.app.session(AGENT, None, None);
    assert_eq!(
        early.call("start", json!({})).unwrap_err().code,
        Code::NotReady
    );
    pc.ask("setup.create", json!({"computer_name": "Desk"}));
    pc.save("fact", "Coffee", "No sugar.");
    for (tool, params) in [
        ("start", json!({})),
        ("recall", json!({})),
        ("remember", json!({"title": "x", "text": "y"})),
        ("chats", json!({})),
    ] {
        let refused = early.call(tool, params).unwrap_err();
        assert_eq!(refused.code, Code::NotAllowed);
    }
    assert_eq!(pc.titles(), ["Coffee"]);
    pc.connect(&Computer::all_options());
    assert!(call(&early, "recall", json!({})).contains("Coffee"));
    let used = pc.ask("agents.list", json!({}))["agents"][0]["last_used"].clone();
    assert!(used.is_i64());
    assert_eq!(
        early.call("format_disk", json!({})).unwrap_err().code,
        Code::Invalid
    );
    let typo = early.call("recall", json!({"querry": "x"})).unwrap_err();
    assert!(typo.message.contains("querry"), "{}", typo.message);
}

#[test]
fn an_agent_starts_with_what_the_others_know() {
    let pc = Computer::ready("Desk");
    pc.save("instruction", "Language", "Answer in German.");
    pc.save("fact", "Coffee", "No sugar in the coffee.");
    let folder = pc.dir.path().join("code").join("site");
    let work = json!({"title": "Work", "folders": [folder], "agents": [AGENT, "other-helper"]});
    pc.ask("areas.save", work);
    let rule = json!({"kind": "instruction", "area": "work", "title": "Tests", "text": "Run the tests first."});
    pc.ask("items.save", rule);
    let (testy, helper) = two_agents(&pc);

    // This agent has the personal things in its own file already, so they are not repeated.
    let start = call(&testy, "start", json!({"folder": folder.join("src")}));
    assert!(
        start.starts_with("This work belongs to the area work (Work)."),
        "{start}"
    );
    assert!(start.contains("Run the tests first."), "{start}");
    assert!(
        !start.contains("Answer in German.") && !start.contains("No sugar"),
        "{start}"
    );
    assert!(start.contains("Other areas: personal (Personal)."));
    // The other one has no such file.
    let start = call(&helper, "start", json!({"folder": folder}));
    assert!(
        start.contains("Answer in German.") && start.contains("No sugar"),
        "{start}"
    );

    // One agent leaves the work, the other one goes on.
    let handoff = json!({"goal": "Build the page", "done": "The head.", "files": ["index.html"], "next": "Write the foot."});
    assert!(call(&testy, "handoff", handoff).contains("in the area work"));
    let task = json!({"title": "Write the foot", "files": ["index.html"]});
    call(&testy, "task", task);
    let start = call(&helper, "start", json!({}));
    for text in [
        "## Last handoff",
        "from Testy",
        "Write the foot.",
        "- index.html",
        "## Open tasks",
    ] {
        assert!(start.contains(text), "{text} is missing in {start}");
    }
    let note = pc
        .app
        .session(AGENT, None, Some(folder.clone()))
        .start_note()
        .unwrap();
    assert!(
        note.contains("Last handoff") && note.contains("Run the tests first."),
        "{note}"
    );
    // Nothing to say in other folders.
    let elsewhere = pc.app.session(AGENT, None, Some(pc.dir.path().into()));
    assert_eq!(elsewhere.start_note().unwrap(), "");
}

fn link(target: &std::path::Path, link: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "mklink", "/J"]).arg(link).arg(target);
        assert!(command.output().unwrap().status.success());
    }
}

/// On a Mac, even the folders for temporary files are behind a link. If Mytopus took such a folder
/// for another one, notes about the work would be visible to agents that may not see them.
#[test]
fn a_folder_is_the_same_by_each_of_its_names() {
    let pc = Computer::ready("Desk");
    pc.connect(&Computer::all_options());
    let path = |name: &str| {
        pc.dir
            .path()
            .join(name.replace('/', std::path::MAIN_SEPARATOR_STR))
    };
    std::fs::create_dir_all(path("disk/site/src")).unwrap();
    link(&path("disk/site"), &path("work"));
    std::fs::create_dir(path("other")).unwrap();
    link(&path("disk"), &path("other/disk"));
    let area = |folder: &str| {
        let session = pc.app.session(AGENT, None, None);
        let start = call(&session, "start", json!({"folder": path(folder)}));
        start.contains("This work belongs to the area work")
    };
    let all = ["work", "work/src", "disk/site", "disk/site/src"];
    let through_two = ["other/disk/site/src"];

    // The person names the link, or the folder itself.
    for named in ["work", "disk/site"] {
        let request = json!({"title": "Work", "folders": [path(named)], "agents": [AGENT]});
        let id = pc.ask("areas.save", request)["id"].clone();
        for folder in all.iter().chain(&through_two) {
            assert!(area(folder), "{folder} is in {named}");
        }
        assert!(!area("disk") && !area("other"));
        // It can't belong to two areas, whatever it is called.
        for other in ["work", "disk/site"] {
            let request = json!({"title": "Play", "folders": [path(other)]});
            assert_eq!(pc.fail("areas.save", request).code, Code::Exists);
        }
        let shown = pc.ask("areas.list", json!({}))["areas"][1]["folders"].clone();
        assert_eq!(shown, json!([path(named)]));
        pc.ask("areas.delete", json!({"id": id}));
        assert!(!area("work"));
    }

    // A link in one area that leads to another one belongs to the place it leads to.
    let areas = [("Outside", "other"), ("Work", "disk/site")];
    for (title, folder) in areas {
        let request = json!({"title": title, "folders": [path(folder)], "agents": [AGENT]});
        pc.ask("areas.save", request);
    }
    assert!(area("other/disk/site"));
    assert!(!area("other/disk") && !area("other"));
}

#[test]
fn two_agents_never_do_the_same_task() {
    let pc = Computer::ready("Desk");
    let (testy, helper) = two_agents(&pc);
    let foot = id_in(&call(
        &testy,
        "task",
        json!({"title": "Foot", "text": "Write it."}),
    ));
    let head = id_in(&call(
        &testy,
        "task",
        json!({"title": "Head", "files": ["a.html"], "state": "claimed"}),
    ));
    let taken = helper
        .call("task", json!({"id": head, "state": "claimed"}))
        .unwrap_err();
    assert!(
        taken.message.contains("works on this task"),
        "{}",
        taken.message
    );
    let changed = helper.call("task", json!({"id": head, "text": "Something else."}));
    assert!(changed.is_err());
    let answer = call(
        &helper,
        "task",
        json!({"id": foot, "state": "claimed", "files": ["a.html"], "branch": "foot"}),
    );
    assert!(
        answer.contains("Helper works on it") && answer.contains("Careful:"),
        "{answer}"
    );
    let list = call(&testy, "tasks", json!({}));
    assert!(
        list.contains("Testy works on it") && list.contains("branch foot"),
        "{list}"
    );
    call(
        &helper,
        "task",
        json!({"id": foot, "state": "done", "note": "It has three links."}),
    );
    let whole = call(&testy, "recall", json!({"id": foot}));
    assert!(
        whole.contains("Write it.") && whole.contains("It has three links."),
        "{whole}"
    );
    assert!(!call(&testy, "tasks", json!({})).contains("Foot"));
    assert!(call(&testy, "tasks", json!({"closed": true})).contains("Foot"));
    assert_eq!(
        testy
            .call("task", json!({"text": "No title"}))
            .unwrap_err()
            .code,
        Code::Invalid
    );
}

#[test]
fn facts_are_not_replaced_by_accident() {
    let pc = Computer::ready("Desk");
    let (testy, helper) = two_agents(&pc);
    let coffee = json!({"title": "Coffee", "text": "No sugar.", "tags": ["drinks"]});
    let id = id_in(&call(&testy, "remember", coffee.clone()));
    assert!(
        call(
            &testy,
            "remember",
            json!({"title": "Coffee", "text": "No sugar.", "id": id})
        )
        .contains("nothing was changed")
    );
    let known = helper
        .call(
            "remember",
            json!({"title": "Coffee", "text": "Two sugars."}),
        )
        .unwrap_err();
    assert_eq!(known.code, Code::Exists);
    assert!(
        known.message.contains(&id) && known.message.contains("No sugar."),
        "{}",
        known.message
    );
    call(
        &helper,
        "remember",
        json!({"id": id, "title": "Coffee", "text": "Two sugars."}),
    );
    let found = call(&testy, "recall", json!({"query": "coffee"}));
    assert!(
        found.contains("Two sugars.")
            && found.contains("from Helper")
            && found.contains("tags: drinks"),
        "{found}"
    );

    call(&testy, "forget", json!({"ids": [id]}));
    assert!(call(&testy, "recall", json!({"query": "coffee"})).starts_with("Nothing found"));
    assert_eq!(
        testy.call("forget", json!({"ids": [id]})).unwrap_err().code,
        Code::NotFound
    );
    // The person can take everything back.
    let deleted = pc.ask("items.list", json!({"deleted": true}))["items"][0]["id"].clone();
    pc.ask("items.restore", json!({"ids": [deleted]}));
    assert_eq!(pc.titles(), ["Coffee"]);

    // Rules can't be deleted or changed by an agent.
    let rule = pc.save("instruction", "Language", "Answer in German.");
    let forget = testy.call("forget", json!({"ids": [rule]})).unwrap_err();
    assert_eq!(forget.code, Code::NotAllowed);
    let as_fact = testy.call(
        "remember",
        json!({"id": rule, "title": "Language", "text": "Answer in French."}),
    );
    assert_eq!(as_fact.unwrap_err().code, Code::Invalid);
}

#[test]
fn long_texts_and_files_of_skills() {
    let pc = Computer::ready("Desk");
    let (testy, _) = two_agents(&pc);
    let long: String = (0..6000).map(|n| format!("line {n}\n")).collect();
    let id = pc.save("fact", "Long", &long);
    let first = call(&testy, "recall", json!({"id": id}));
    assert!(first.contains("line 0\n") && first.len() < 32_000);
    let next: usize = {
        let (_, rest) = first.rsplit_once("`from`: ").unwrap();
        rest.trim().trim_end_matches('.').parse().unwrap()
    };
    let second = call(&testy, "recall", json!({"id": id, "from": next}));
    let mut all = first
        .split_once("\n\n")
        .unwrap()
        .1
        .split_once("\n\nThe text goes on")
        .unwrap()
        .0
        .to_owned();
    all.push_str(second.split_once("\n\n").unwrap().1);
    assert!(all.starts_with("line 0\n"));
    let results = call(&testy, "recall", json!({"query": "long"}));
    assert!(results.len() < 1_500, "{}", results.len());

    let skill = json!({"kind": "skill", "area": "personal", "title": "pdf", "text": "Reads PDF files.",
        "files": [{"path": "docs/more.md", "text": "More about it."}]});
    let id = pc.ask("items.save", skill)["id"].clone();
    let whole = call(&testy, "recall", json!({"id": id}));
    assert!(whole.contains("docs/more.md"), "{whole}");
    let file = call(&testy, "recall", json!({"id": id, "file": "docs/more.md"}));
    assert!(file.contains("More about it."));
    let missing = testy
        .call("recall", json!({"id": id, "file": "../x"}))
        .unwrap_err();
    assert!(missing.hint.unwrap().contains("docs/more.md"));
}

#[test]
fn a_chat_that_goes_astray_is_stopped() {
    let pc = Computer::ready("Desk");
    let (testy, helper) = two_agents(&pc);
    let mut saved = 0;
    let refused = loop {
        match testy.call(
            "remember",
            json!({"title": format!("Fact {saved}"), "text": format!("Text {saved}")}),
        ) {
            Ok(_) => saved += 1,
            Err(e) => break e,
        }
        assert!(saved <= 200);
    };
    assert_eq!((saved, refused.code), (120, Code::NotAllowed));
    assert!(testy.call("recall", json!({})).is_ok());
    assert!(
        helper
            .call("remember", json!({"title": "Other", "text": "Fine."}))
            .is_ok()
    );
    let undone = pc.ask(
        "activity.undo_chat",
        json!({"agent": AGENT, "session": "one"}),
    );
    assert_eq!(undone["undone"], 120);
    assert_eq!(pc.titles(), ["Other"]);
}

#[test]
fn chats_are_kept_and_continued_elsewhere() {
    let pc = Computer::ready("Desk");
    let (_, helper) = two_agents(&pc);
    let folder = pc.dir.path().join("code");
    let talk = |words: &str| format!("{}\n{words}\nI did that.\n", folder.display());
    pc.write_testy("chats/old.txt", &talk("Paint the old fence"));
    pc.app.work_once();
    assert_eq!(
        pc.ask("chats.list", json!({}))["total"],
        0,
        "nothing is saved before the person says so"
    );
    assert!(call(&helper, "chats", json!({})).starts_with("No saved chat"));

    pc.ask(
        "areas.save",
        json!({"id": "personal", "title": "Personal", "chats": "full"}),
    );
    pc.write_testy("chats/new.txt", &talk("Paint the green door"));
    pc.write_testy("chats/broken.txt", "damaged");
    pc.app.work_once();
    let list = pc.ask("chats.list", json!({}));
    assert_eq!(
        (&list["total"], &list["chats"][0]["title"]),
        (&json!(1), &json!("Paint the green door")),
        "{list}"
    );
    assert_eq!(pc.ask("chats.bring_in", json!({}))["added"], 1);
    let hits = pc.ask("chats.list", json!({"query": "fence"}));
    assert_eq!(
        (&hits["total"], &hits["chats"][0]["title"]),
        (&json!(1), &json!("Paint the old fence"))
    );

    let found = call(&helper, "chats", json!({"query": "door"}));
    assert!(
        found.contains("Paint the green door") && found.contains("Testy"),
        "{found}"
    );
    let id = id_in(&found);
    let messages = call(&helper, "chat", json!({"id": id, "from": 1}));
    assert!(
        messages.contains("1. Person: Paint the green door")
            && messages.contains("2. Agent: I did that."),
        "{messages}"
    );
    let newest = call(&helper, "chat", json!({}));
    assert!(
        newest.contains("Paint the") && newest.contains("I did that."),
        "{newest}"
    );

    let door = list["chats"][0]["id"].clone();
    assert!(
        pc.ask("chats.continue", json!({"id": door}))["text"]
            .as_str()
            .unwrap()
            .contains("green door")
    );
    let whole = pc.ask("chats.get", json!({"id": door}));
    assert_eq!(
        (&whole["total"], &whole["messages"][1]["role"]),
        (&json!(2), &json!("agent"))
    );
    pc.ask("areas.save", json!({"title": "Secret"}));
    pc.ask("chats.move", json!({"ids": [door], "area": "secret"}));
    assert!(!call(&helper, "chats", json!({"query": "door"})).contains("green door"));
    pc.ask("chats.erase", json!({"id": door}));
    assert_eq!(pc.ask("chats.list", json!({}))["total"], 1);
    pc.app.work_once();
    assert_eq!(
        pc.ask("chats.list", json!({}))["total"],
        1,
        "an erased chat does not come back"
    );
}
