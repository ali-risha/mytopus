//! Things that are in the brain twice: Mytopus flags them, and the person keeps one.

mod common;

use common::Computer;
use serde_json::{Value, json};

fn save(pc: &Computer, kind: &str, title: &str, text: &str) -> String {
    let what = json!({"kind": kind, "area": "personal", "title": title, "text": text});
    pc.ask("items.save", what)["id"].as_str().unwrap().into()
}

fn doubles(pc: &Computer) -> Vec<Value> {
    let list = pc.ask("waiting.list", json!({}));
    let doubles = list["doubles"].as_array().unwrap().clone();
    assert_eq!(pc.ask("state", json!({}))["waiting"], doubles.len());
    doubles
}

fn ids(double: &Value) -> Vec<String> {
    let items = double["items"].as_array().unwrap().iter();
    items
        .map(|one| one["id"].as_str().unwrap().into())
        .collect()
}

/// Two rules with the same words, as when two computers bring in the same.
fn two_rules(pc: &Computer) -> (String, String) {
    let one = save(pc, "instruction", "Bakery", "- Opens at 7:00.");
    let two = save(pc, "instruction", "Bakery on lab", "- Opens at 8:00.");
    assert!(doubles(pc).is_empty());
    pc.ask(
        "items.save",
        json!({"id": two, "kind": "instruction", "area": "personal", "title": "Bakery on lab",
            "text": "- Opens at 7:00.\n"}),
    );
    (one, two)
}

#[test]
fn the_person_keeps_one_and_can_bring_the_other_back() {
    let pc = Computer::ready("Desk");
    let (one, two) = two_rules(&pc);
    let found = doubles(&pc);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(ids(&found[0]), [one.clone(), two.clone()]);
    assert_eq!(found[0]["items"][1]["title"], "Bakery on lab");
    assert_eq!(
        found[0]["text"].as_str().unwrap().trim(),
        "- Opens at 7:00."
    );

    // It has to be one of them.
    let other = save(&pc, "fact", "Flour", "From Millstone.");
    let request = json!({"ids": [one, two], "keep": other});
    assert!(pc.app.call("waiting.keep", request).is_err());
    pc.ask("items.delete", json!({"ids": [other]}));
    pc.ask("items.erase", json!({"id": other}));

    pc.ask("waiting.keep", json!({"ids": [one, two], "keep": one}));
    assert!(doubles(&pc).is_empty());
    assert_eq!(pc.ask("items.list", json!({}))["total"], 1);
    let deleted = pc.ask("items.list", json!({"deleted": true}));
    assert_eq!(deleted["items"][0]["id"], two);
    pc.ask("items.restore", json!({"ids": [two]}));
    assert_eq!(doubles(&pc).len(), 1);
}

#[test]
fn both_can_stay_until_there_is_a_third() {
    let pc = Computer::ready("Desk");
    let (one, two) = two_rules(&pc);
    pc.ask("waiting.keep", json!({"ids": [two, one]}));
    assert!(doubles(&pc).is_empty());
    assert_eq!(pc.ask("items.list", json!({}))["total"], 2);

    let three = save(&pc, "instruction", "Shop", "- Opens at 7:00.");
    let found = doubles(&pc);
    assert_eq!(ids(&found[0]), [one, two, three]);
}

#[test]
fn nothing_is_deleted_that_was_changed_in_the_meantime() {
    let pc = Computer::ready("Desk");
    let (one, two) = two_rules(&pc);
    pc.ask(
        "items.save",
        json!({"id": two, "kind": "instruction", "area": "personal", "title": "Bakery on lab",
            "text": "- Opens at 6:30."}),
    );
    let request = json!({"ids": [one, two], "keep": one});
    let error = pc.app.call("waiting.keep", request).unwrap_err();
    assert!(error.message.contains("not the same"), "{error:?}");
    assert_eq!(pc.ask("items.list", json!({}))["total"], 2);
}

#[test]
fn only_what_is_really_the_same_counts() {
    let pc = Computer::ready("Desk");
    save(&pc, "fact", "Hours", "Opens at 7:00.");
    save(&pc, "instruction", "Hours", "Opens at 7:00.");
    save(&pc, "fact", "Flour", "Opens at 7:00, says Millstone.");
    pc.ask(
        "items.save",
        json!({"kind": "fact", "area": "personal", "title": "Hours with a tag",
            "text": "Opens at 7:00.", "tags": ["shop"]}),
    );
    // Another area can have the same on purpose.
    let area = pc.ask("areas.save", json!({"title": "Work"}))["id"].clone();
    pc.ask(
        "items.save",
        json!({"kind": "fact", "area": area, "title": "Hours at work", "text": "Opens at 7:00."}),
    );
    let found = doubles(&pc);
    assert!(found.is_empty(), "{found:#?}");
}
