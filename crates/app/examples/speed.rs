//! How fast is Mytopus with a large memory? This makes a throw-away brain with invented facts and
//! chats, and measures what people and agents wait for. Nothing outside of its folder is read or
//! changed.
//!
//! `cargo run --release -p mytopus-app --example speed [<facts> [<chats> [<folder>]]]`
//!
//! With a folder, the brain stays there afterwards, for looking at other things with it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, io};

use mytopus_agents::Machine;
use mytopus_app::{App, Places};
use serde_json::{Value, json};
use walkdir::WalkDir;

fn main() -> io::Result<()> {
    let number = |place: usize, usual: usize| {
        env::args()
            .nth(place)
            .map_or(usual, |n| n.parse().expect("a number"))
    };
    let (facts, chats) = (number(1, 5_000), number(2, 500));
    let temporary = tempfile::tempdir()?;
    let named = env::args_os().nth(3).map(PathBuf::from);
    let dir = named.unwrap_or_else(|| temporary.path().to_owned());
    let mut words = Words(1);

    println!("Making a brain with {facts} facts and {chats} chats");
    let desk = computer(&dir.join("desk"))?;
    make_chats(&dir.join("desk/user"), chats, &mut words)?;
    ask(&desk, "setup.create", json!({"computer_name": "Desk"}));
    let mut last = Instant::now();
    for number in 1..=facts {
        let (title, text) = (words.some(5), words.some(40));
        ask(
            &desk,
            "items.save",
            json!({"kind": "fact", "area": "personal", "title": title, "text": text}),
        );
        if number % 1000 == 0 {
            print(&format!("one fact, number {number}"), last.elapsed() / 1000);
            last = Instant::now();
        }
    }
    let options =
        json!({"text": true, "skills": true, "tools": true, "extras": true, "start_note": true});
    let preview = ask(
        &desk,
        "agents.preview",
        json!({"id": "claude-code", "options": options}),
    );
    ask(
        &desk,
        "agents.connect",
        json!({"id": "claude-code", "options": options, "stamp": preview["stamp"]}),
    );
    ask(
        &desk,
        "areas.save",
        json!({"id": "personal", "title": "Personal", "chats": "full"}),
    );
    once("all chats", || ask(&desk, "chats.bring_in", json!({})));
    once("folder and history", || desk.work_once());
    let storage = json!({"type": "folder", "path": dir.join("storage")});
    fs::create_dir_all(dir.join("storage"))?;
    ask(&desk, "copy.set", json!({"place": storage}));
    once("encrypted copy", || desk.work_once());
    often("background work without news", || desk.work_once());
    drop(desk);

    println!("\nWhat an agent waits for");
    often("start note, in a new program", || {
        let app = computer(&dir.join("desk")).unwrap();
        app.session("claude-code", None, None).start_note().unwrap()
    });
    let desk = computer(&dir.join("desk"))?;
    let agent = desk.session("claude-code", Some("speed"), None);
    let call = |tool: &str, params: Value| agent.call(tool, params).unwrap();
    often("start", || call("start", json!({})));
    let (often_used, rare) = (word(3), word(15_000));
    often("recall, a frequent word", || {
        call("recall", json!({"query": often_used}))
    });
    often("recall, three words", || {
        call(
            "recall",
            json!({"query": format!("{often_used} {rare} {}", word(40))}),
        )
    });
    often("remember", || {
        call(
            "remember",
            json!({"title": words.some(5), "text": words.some(40)}),
        )
    });
    often("chats, a frequent word", || {
        call("chats", json!({"query": often_used}))
    });

    println!("\nWhat the screens wait for");
    often("state", || ask(&desk, "state", json!({})));
    often("first page of the memory", || {
        ask(&desk, "items.list", json!({}))
    });
    often("search in the memory", || {
        ask(&desk, "items.list", json!({"query": rare}))
    });
    often("list of chats", || ask(&desk, "chats.list", json!({})));
    often("background work after a change", || {
        ask(
            &desk,
            "items.save",
            json!({"kind": "fact", "area": "personal", "title": words.some(5), "text": words.some(9)}),
        );
        desk.work_once();
    });

    println!("\nAnother computer");
    let kit = ask(&desk, "recovery.new", json!({}))["kit"].clone();
    let key = kit["key"].as_str().expect("a key").to_owned();
    ask(
        &desk,
        "recovery.confirm",
        json!({"typed": key[key.len() - 6..]}),
    );
    desk.work_once();
    let laptop = computer(&dir.join("laptop"))?;
    once("getting everything with the recovery kit", || {
        let open = json!({"key": key, "place": storage});
        ask(&laptop, "setup.recover_open", open);
        let finish = json!({"computer_name": "Laptop", "remove": []});
        ask(&laptop, "setup.recover", finish)
    });
    once("folder and history", || laptop.work_once());

    println!("\nSpace on the disk");
    for (name, path) in [
        ("brain", "desk/home/vault"),
        ("folder for people", "desk/user/Mytopus"),
        ("git history", "desk/home/history.git"),
        ("encrypted copy", "storage"),
    ] {
        println!("  {name:<44} {:>8.1} MB", size(&dir.join(path)));
    }
    Ok(())
}

/// A computer whose files are all below one folder.
fn computer(dir: &Path) -> io::Result<App> {
    let mut machine = Machine::this_computer().expect("there is a personal folder");
    machine.home = dir.join("user");
    machine.vars.clear();
    fs::create_dir_all(dir.join("home"))?;
    fs::create_dir_all(&machine.home)?;
    // The keys are in files, not in the real keychain.
    fs::write(dir.join("home/keychain"), "file\n")?;
    Ok(App::new(Places {
        home: dir.join("home"),
        brain: machine.home.join("Mytopus"),
        program: env::current_exe()?,
        machine,
    }))
}

fn ask(app: &App, method: &str, params: Value) -> Value {
    match app.call(method, params) {
        Ok(answer) => answer,
        Err(problem) => panic!("{method}: {problem:?}"),
    }
}

/// Chats as Claude Code saves them, with 60 messages each.
fn make_chats(home: &Path, count: usize, words: &mut Words) -> io::Result<()> {
    let folder = home.join(".claude/projects/bakery");
    fs::create_dir_all(&folder)?;
    for chat in 0..count {
        let id = format!("7d0f3c52-1111-4222-8333-{chat:012}");
        let mut lines = String::new();
        for number in 0..60 {
            let (role, content) = match number % 2 {
                0 => ("user", json!(words.some(25))),
                _ => (
                    "assistant",
                    json!([{"type": "text", "text": words.some(120)}]),
                ),
            };
            let line = json!({
                "type": role, "sessionId": id, "uuid": format!("m-{number}"),
                "parentUuid": (number > 0).then(|| format!("m-{}", number - 1)),
                "timestamp": format!("2026-05-01T08:{number:02}:00.000Z"),
                "cwd": home.join("bakery"), "isSidechain": false, "version": "2.1.0",
                "message": {"role": role, "content": content},
            });
            lines += &format!("{line}\n");
        }
        fs::write(folder.join(format!("{id}.jsonl")), lines)?;
    }
    Ok(())
}

/// Always the same invented words, so that different runs can be compared.
struct Words(u64);

impl Words {
    fn number(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as usize % below
    }

    /// As in every language, a few words are used much more often than all others.
    fn some(&mut self, count: usize) -> String {
        let mut text = Vec::new();
        for _ in 0..count {
            let below = [30, 300, 3_000, 30_000][self.number(4)];
            text.push(word(self.number(below)));
        }
        text.join(" ")
    }
}

fn word(mut number: usize) -> String {
    let mut word = String::new();
    for _ in 0..3 {
        word.push(char::from(b"bdfgklmnprstvz"[number % 14]));
        word.push(char::from(b"aeiou"[number / 14 % 5]));
        number /= 14 * 5;
    }
    word
}

fn once<T>(what: &str, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = run();
    print(what, start.elapsed());
    result
}

/// Does something several times and prints how long it usually takes.
fn often<T>(what: &str, mut run: impl FnMut() -> T) {
    let mut times = [Duration::ZERO; 9];
    for time in &mut times {
        let start = Instant::now();
        run();
        *time = start.elapsed();
    }
    times.sort();
    print(what, times[times.len() / 2]);
}

fn print(what: &str, time: Duration) {
    println!("  {what:<44} {:>8.1} ms", time.as_secs_f64() * 1000.0);
}

fn size(path: &Path) -> f64 {
    let files = WalkDir::new(path).into_iter().filter_map(Result::ok);
    let sizes = files.filter_map(|f| f.metadata().ok().filter(|m| m.is_file()));
    sizes.map(|m| m.len()).sum::<u64>() as f64 / 1e6
}
