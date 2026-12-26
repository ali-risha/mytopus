//! A computer becomes a part of its brain once more, and its readable folder is still the one from
//! before. Nothing may come back that was deleted in the meantime, and nothing may get lost.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use common::{Computer, Memory};
use mytopus_core::folder::{self, Report};
use mytopus_core::ids::ItemId;
use mytopus_core::items::{Draft, Who};
use mytopus_core::op::Kind;
use mytopus_core::setup::remove_computer;
use mytopus_core::spaces::PERSONAL;
use tempfile::TempDir;

/// Two computers that share a brain. The laptop has a readable folder.
struct Case {
    remote: Memory,
    desk: Computer,
    laptop: Computer,
    dir: PathBuf,
    _temp: TempDir,
}

fn add(computer: &mut Computer, kind: Kind, name: &str, text: &str) -> ItemId {
    let draft = Draft::new(kind, PERSONAL, name, text);
    let saved = computer.opened.store.save(&Who::Person, draft);
    saved.unwrap().id
}

fn checkout(computer: &Computer) -> PathBuf {
    computer.dir.path().join("checkout.json")
}

impl Case {
    fn new() -> Self {
        let remote = Memory::default();
        let (mut desk, _) = Computer::first("Desk");
        desk.sync(&remote);
        let laptop = desk.invite(&remote, "Laptop");
        let temp = tempfile::tempdir().unwrap();
        Self {
            remote,
            desk,
            laptop,
            dir: temp.path().join("Mytopus"),
            _temp: temp,
        }
    }

    fn look(&mut self) -> Report {
        folder::sync(&mut self.laptop.opened.store, &self.dir).unwrap()
    }

    /// Everything from the desk is on the laptop, and in its folder.
    fn bring_over(&mut self) {
        self.desk.sync(&self.remote);
        self.laptop.sync(&self.remote);
        assert_eq!(self.look().problems, []);
        assert_eq!(self.look(), Report::default());
    }

    /// The laptop is removed. From now on it does not hear of anything.
    fn shut_out(&mut self) {
        let id = self.laptop.opened.store.me().clone();
        remove_computer(&mut self.desk.opened.store, &id).unwrap();
        self.desk.sync(&self.remote);
    }

    /// The person adds the laptop again. The app leaves the notes about the folder where they are.
    fn come_back(&mut self, with_notes: bool) {
        self.desk.sync(&self.remote);
        let new = self.desk.invite(&self.remote, "Laptop");
        if with_notes {
            fs::copy(checkout(&self.laptop), checkout(&new)).unwrap();
        }
        self.laptop = new;
    }

    /// What the desk hears of that.
    fn tell_desk(&mut self) {
        self.laptop.sync(&self.remote);
        self.desk.sync(&self.remote);
    }

    fn files(&self) -> BTreeSet<String> {
        fn walk(dir: &Path, root: &Path, found: &mut BTreeSet<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, root, found);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                    found.insert(name.replace('\\', "/"));
                }
            }
        }
        let mut found = BTreeSet::new();
        walk(&self.dir, &self.dir, &mut found);
        found.remove("START-HERE.md");
        found
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.join(path)).unwrap()
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.dir.join(path), text).unwrap();
    }
}

fn set<const N: usize>(list: [&str; N]) -> BTreeSet<String> {
    list.map(str::to_owned).into()
}

/// The texts of all facts by their names. Two with the same name are shown together.
fn facts(computer: &Computer) -> BTreeMap<String, BTreeSet<String>> {
    let mut facts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for view in computer.opened.store.views(&Who::Person) {
        if view.kind == Kind::Fact {
            let texts = facts.entry(view.body.name.clone()).or_default();
            texts.insert(view.body.text.clone());
        }
    }
    facts
}

#[test]
fn what_was_deleted_in_the_meantime_stays_away() {
    for with_notes in [true, false] {
        let mut case = Case::new();
        add(&mut case.desk, Kind::Fact, "Tea", "Two bags.");
        let coffee = add(&mut case.desk, Kind::Fact, "Coffee", "Black.");
        let address = add(&mut case.desk, Kind::Fact, "Old address", "Elm Street 5");
        let illness = add(&mut case.desk, Kind::Fact, "Illness", "Nobody may read it.");
        let rule = add(&mut case.desk, Kind::Instruction, "Tone", "Be brief.");
        let secret_rule = add(&mut case.desk, Kind::Instruction, "Diet", "No sugar.");
        let task = add(&mut case.desk, Kind::Task, "Call", "Call the doctor.");
        add(&mut case.desk, Kind::Skill, "notes", "# How to take notes");
        let skill = add(&mut case.desk, Kind::Skill, "pills", "# Which pills");
        case.bring_over();
        assert_eq!(case.files().len(), 9);

        case.shut_out();
        let store = &mut case.desk.opened.store;
        let deleted = [address, rule, task];
        store.delete(&Who::Person, &deleted).unwrap();
        for id in [&illness, &secret_rule] {
            store.forget(&Who::Person, id).unwrap();
        }
        if with_notes {
            // The file of a skill does not say to which entry it belongs. Only the notes do.
            store.forget(&Who::Person, &skill).unwrap();
        }
        case.desk.edit(&coffee, "With milk.");
        case.come_back(with_notes);

        let report = case.look();
        assert_eq!((report.taken, &report.problems), (0, &vec![]));
        assert_eq!(case.look(), Report::default());
        let mut expected = set([
            "personal/facts/coffee.md",
            "personal/facts/tea.md",
            "personal/skills/notes/SKILL.md",
        ]);
        if !with_notes {
            expected.insert("personal/skills/pills/SKILL.md".into());
        }
        assert_eq!(case.files(), expected);
        assert!(case.read("personal/facts/coffee.md").contains("With milk."));

        case.tell_desk();
        for computer in [&case.desk, &case.laptop] {
            assert_eq!(facts(computer).len(), 2);
            assert_eq!(computer.opened.store.waiting().len(), 0);
            assert_eq!(computer.opened.store.deleted().len(), 3);
        }
    }
}

/// The laptop was shut out before it could send these. The files are all that is left of them.
#[test]
fn what_the_brain_never_heard_of_is_not_lost() {
    let mut case = Case::new();
    let tea = add(&mut case.desk, Kind::Fact, "Tea", "Two bags.");
    let shop = add(&mut case.desk, Kind::Fact, "Shop", "Closed on Monday.");
    let garage = add(&mut case.desk, Kind::Fact, "Garage", "The code is 1.");
    add(&mut case.desk, Kind::Fact, "Garden", "Water it.");
    case.bring_over();
    case.shut_out();

    // Changes that the laptop still made in its old brain,
    case.laptop.edit(&tea, "Three bags.");
    case.laptop.edit(&garage, "The code is 2.");
    add(&mut case.laptop, Kind::Fact, "Trip", "To the sea.");
    add(&mut case.laptop, Kind::Instruction, "Units", "Use meters.");
    case.look();
    // and changes in its files after that.
    let path = "personal/facts/garden.md";
    let text = case.read(path).replace("Water it.", "Water it twice.");
    case.write(path, &text);
    let path = "personal/facts/shop.md";
    let text = case.read(path).replace("Monday", "Tuesday");
    case.write(path, &text);

    let store = &mut case.desk.opened.store;
    store.delete(&Who::Person, &[shop, garage]).unwrap();
    case.come_back(true);
    for _ in 0..3 {
        let report = case.look();
        // The person has to decide about these two.
        let problems = report.problems.iter();
        let problems: BTreeSet<String> = problems.map(|p| p.path.clone()).collect();
        assert_eq!(
            problems,
            set(["personal/facts/garage.md", "personal/facts/shop.md"])
        );
        assert!(report.problems[0].message.contains("was deleted"));
    }
    case.tell_desk();
    let mut expected = BTreeMap::from([
        ("Garden".to_owned(), set(["Water it twice."])),
        ("Tea".to_owned(), set(["Two bags.", "Three bags."])),
        ("Trip".to_owned(), set(["To the sea."])),
    ]);
    assert_eq!(facts(&case.desk), expected);
    let waiting = case.desk.opened.store.waiting();
    let waiting: Vec<&str> = waiting.iter().map(|w| w.body.text.as_str()).collect();
    assert_eq!(waiting, ["Use meters."]);

    // The person wants to keep one of them, and not the other.
    let text = case.read(path);
    let lines = text.lines().filter(|line| !line.starts_with("id:"));
    case.write(path, &lines.collect::<Vec<_>>().join("\n"));
    fs::remove_file(case.dir.join("personal/facts/garage.md")).unwrap();
    assert_eq!(case.look().problems, []);
    assert_eq!(case.look(), Report::default());
    case.tell_desk();
    expected.insert("Shop".into(), set(["Closed on Tuesday."]));
    assert_eq!(facts(&case.desk), expected);
}

/// While the laptop is shut out, its folder is of no use, so the person deletes some of it. That is
/// no wish to delete it in the brain.
#[test]
fn files_that_were_deleted_in_between_come_back() {
    let mut case = Case::new();
    for n in 0..8 {
        add(
            &mut case.desk,
            Kind::Fact,
            &format!("Fact {n}"),
            &format!("text {n}"),
        );
    }
    case.bring_over();
    let all = case.files();
    case.shut_out();
    for n in 0..3 {
        fs::remove_file(case.dir.join(format!("personal/facts/fact-{n}.md"))).unwrap();
    }
    case.come_back(true);
    let report = case.look();
    assert_eq!(
        (report.taken, report.written, report.problems),
        (0, 3, vec![])
    );
    assert_eq!(case.files(), all);
    case.tell_desk();
    assert_eq!(facts(&case.desk).len(), 8);
    // From now on it is one again.
    fs::remove_file(case.dir.join("personal/facts/fact-0.md")).unwrap();
    assert_eq!(case.look().taken, 1);
    case.tell_desk();
    assert_eq!(facts(&case.desk).len(), 7);
}

/// The copy was not complete when the computer came back. A file whose text the brain does not have
/// yet stays as it is, and nothing old is written over the new text.
#[test]
fn a_file_waits_until_its_text_has_arrived() {
    let mut case = Case::new();
    let tea = add(&mut case.desk, Kind::Fact, "Tea", "Two bags.");
    case.bring_over();
    case.shut_out();
    // Large enough for a file of its own.
    let long = "Three bags. ".repeat(3000);
    case.desk.edit(&tea, &long);
    case.come_back(false);
    let blobs = case.laptop.dir.path().join("vault/blobs");
    let aside = case.laptop.dir.path().join("aside");
    fs::rename(&blobs, &aside).unwrap();
    let keychain = mytopus_core::keychain::in_file(case.laptop.dir.path());
    let reopen = || mytopus_core::setup::open(case.laptop.dir.path(), &*keychain).unwrap();
    let mut early = reopen();
    let report = folder::sync(&mut early.store, &case.dir).unwrap();
    assert_eq!((report.taken, report.unfinished), (0, true));
    assert!(case.read("personal/facts/tea.md").contains("Two bags."));
    drop(early);

    let _ = fs::remove_dir_all(&blobs);
    fs::rename(&aside, &blobs).unwrap();
    let mut later = reopen();
    let report = folder::sync(&mut later.store, &case.dir).unwrap();
    assert_eq!((report.taken, report.problems), (0, vec![]));
    let text = case.read("personal/facts/tea.md");
    assert!(text.contains("Three bags."));
}

/// The files of a skill don't say to which entry they belong. An agent has proposed a newer version
/// in the meantime, and only the person decides about that.
#[test]
fn old_files_are_no_answer_to_a_proposal() {
    let mut case = Case::new();
    let agent = Who::Agent {
        id: "codex".into(),
        session: "one".into(),
    };
    let ids = ["notes", "bread"].map(|name| add(&mut case.desk, Kind::Skill, name, "# First"));
    case.bring_over();
    case.shut_out();
    let propose = |case: &mut Case, id: &ItemId, who: &Who, text: &str| {
        let store = &mut case.desk.opened.store;
        let mut draft = Draft::of(&store.view(&Who::Person, id).unwrap());
        draft.text = text.into();
        assert_eq!(store.save(who, draft).unwrap().waiting, *who != Who::Person);
    };
    propose(&mut case, &ids[0], &agent, "# Second, from the agent");
    propose(
        &mut case,
        &ids[1],
        &Who::Person,
        "# Second, from the person",
    );
    case.come_back(false);

    let report = case.look();
    assert_eq!((report.taken, report.waiting), (0, 0));
    assert_eq!(report.problems, []);
    let waiting = case.laptop.opened.store.waiting();
    let waiting: Vec<_> = waiting.iter().map(|w| (&w.id, &*w.body.text)).collect();
    assert_eq!(waiting, [(&ids[0], "# Second, from the agent")]);
    let read = |name: &str| case.read(&format!("personal/skills/{name}/SKILL.md"));
    assert_eq!(read("notes"), "# First");
    assert_eq!(read("bread"), "# Second, from the person");
}
