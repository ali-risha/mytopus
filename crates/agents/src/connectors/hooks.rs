//! The start note: agents can run a small program when a chat starts and read what it prints. Ours
//! tells them about open tasks and the last handoff.

use std::path::Path;

use serde_json::{Value, json};

use super::draft::{Draft, Opened};
use super::edit::{Edit, Format, Settings, Step, What};
use super::files::{below, unknown};
use super::tools::{holds, program_text, update};
use crate::{AgentError, Os, Wanted};

/// Where and how an agent keeps what it runs at the start of a chat.
pub(crate) struct Hook {
    /// The file, inside of the agent's folder.
    pub file: &'static str,
    pub format: Format,
    /// The way to the list for the start of a chat.
    pub list: &'static [&'static str],
    /// The list holds groups, and each group has its own list called `hooks`.
    pub grouped: bool,
    /// A new file needs this number under `version`.
    pub version: Option<u32>,
    pub runner: Runner,
    /// How the agent describes one program to run.
    pub entry: fn(&Start) -> Value,
    /// What our program has to print, so that the agent reads the text.
    pub output: fn(&str) -> Value,
}

/// What the agent starts our program with. On Mac and Linux it is always `sh`, unless the agent
/// needs none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Runner {
    /// Nothing in between: the agent takes the program and its arguments one by one.
    Program,
    /// `cmd.exe` on Windows.
    Cmd,
    /// `cmd.exe` as well, but nobody says how the line gets there. Some programs break the quotes in
    /// a line on the way, so ours has to do without.
    CmdWithoutQuotes,
    /// PowerShell on Windows.
    PowerShell,
}

/// Our command in the forms that agents need.
pub(crate) struct Start {
    pub program: String,
    pub args: [String; 3],
    /// Both together as one line for the shell of the agent. Not for [`Runner::Program`], which
    /// has no shell.
    pub line: String,
    pub windows: bool,
}

/// Agents cut off longer texts, some of them in the middle of a word.
const LONGEST_NOTE: usize = 9_500;
/// Our entry in the record. The tool connections can be in the same file, and none of ours has a
/// name with a space in it.
const KEY: &str = "start note";

/// Whether an entry in the record is the start note, and not a tool connection.
pub(crate) fn is_start_note(name: &str) -> bool {
    name == KEY
}

fn args(agent: &str) -> [String; 3] {
    ["hook", agent, "session-start"].map(str::to_owned)
}

/// The text to print for an agent.
pub(crate) fn output(hook: &Hook, context: &str) -> String {
    let text = shorten(context.trim());
    if text.is_empty() {
        return "{}".to_owned();
    }
    (hook.output)(text).to_string()
}

/// Cuts a long text, after a whole line if possible.
fn shorten(text: &str) -> &str {
    if text.len() <= LONGEST_NOTE {
        return text;
    }
    let cut = text
        .get(..text.floor_char_boundary(LONGEST_NOTE))
        .unwrap_or_default();
    match cut.rfind('\n') {
        Some(end) if end > LONGEST_NOTE / 2 => cut.get(..end).unwrap_or(cut).trim_end(),
        _ => cut,
    }
}

/// The place of one entry: in the list, or in a group of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spot {
    item: usize,
    in_group: Option<usize>,
}

impl Hook {
    fn list(&self) -> Vec<Step<'static>> {
        self.list.iter().map(|key| Step::Key(key)).collect()
    }

    fn path(&self, spot: Spot) -> Vec<Step<'static>> {
        let mut path = self.list();
        path.push(Step::Item(spot.item));
        if let Some(index) = spot.in_group {
            path.extend([Step::Key("hooks"), Step::Item(index)]);
        }
        path
    }

    /// All entries that start Mytopus for this agent.
    fn ours(&self, settings: &Settings, agent: &str) -> Edit<Vec<(Spot, Value)>> {
        let list = settings.get(&self.list())?.map(|list| list.value());
        let mut found = Vec::new();
        for (item, entry) in list
            .iter()
            .filter_map(Value::as_array)
            .flatten()
            .enumerate()
        {
            if !self.grouped {
                let in_group = None;
                found.push((Spot { item, in_group }, entry.clone()));
                continue;
            }
            let group = entry.get("hooks").and_then(Value::as_array);
            for (index, entry) in group.into_iter().flatten().enumerate() {
                let in_group = Some(index);
                found.push((Spot { item, in_group }, entry.clone()));
            }
        }
        found.retain(|(_, entry)| starts_us(entry, agent));
        Ok(found)
    }

    fn add(&self, settings: &mut Settings, entry: &Value) -> Edit<()> {
        if let Some(version) = self.version
            && settings.root().is_none_or(|root| root.is_empty())
        {
            settings.set(&[Step::Key("version")], &version.into())?;
        }
        if self.grouped {
            settings.push(&self.list(), &json!({"hooks": [entry]}))
        } else {
            settings.push(&self.list(), entry)
        }
    }

    fn remove(&self, settings: &mut Settings, spot: Spot) -> Edit<()> {
        let path = self.path(spot);
        if spot.in_group.is_some() {
            // A group with nothing else in it goes completely.
            let group = path.get(..path.len() - 2).unwrap_or(&path);
            let list = settings.get(&[group, &[Step::Key("hooks")]].concat())?;
            if list.is_some_and(|list| list.parts().len() == 1) {
                return settings.remove(group);
            }
        }
        settings.remove(&path)
    }

    /// Takes everything away that was only there for our entry.
    fn tidy(&self, settings: &mut Settings) -> Edit<()> {
        settings.tidy()?;
        let only_version = |root: &What| match root {
            What::Map(pairs) => pairs.iter().all(|pair| pair.name == "version"),
            _ => false,
        };
        if self.version.is_some()
            && settings.is_our_file()
            && settings.root().is_some_and(|root| only_version(&root.what))
        {
            settings.remove(&[Step::Key("version")])?;
            settings.tidy()?;
        }
        Ok(())
    }
}

/// Whether an entry starts Mytopus at the start of a chat.
pub(crate) fn starts_us(entry: &Value, agent: &str) -> bool {
    let args = args(agent);
    let list = entry.get("args").and_then(Value::as_array);
    let line = format!(" {}", args.join(" "));
    list.is_some_and(|list| {
        list.iter()
            .map(Value::as_str)
            .eq(args.iter().map(|a| Some(a.as_str())))
    }) || ["command", "commandWindows", "bash", "powershell"]
        .iter()
        .filter_map(|key| entry.get(key)?.as_str())
        .any(|command| command.trim_end().ends_with(&line))
}

/// Adds the start note, brings it up to date, or removes it if it is not wanted.
pub(crate) fn plan(draft: &mut Draft, wanted: Option<&Wanted>) -> Result<(), AgentError> {
    let agent = draft.agent;
    let Some(table) = &agent.hook else {
        return Ok(());
    };
    let goal = match wanted {
        Some(wanted) => goal(draft, table, &wanted.program)?,
        None => None,
    };
    let path = below(&draft.folder, table.file);
    let trace = args(agent.id).join(" ");
    let Opened::File(data) = draft.open(&path, "the start note", &trace)? else {
        return Ok(());
    };
    let refuse = |why: String| unknown(&path, why);
    let mut settings = draft.settings(table.format, &path, data.as_deref())?;
    let written = draft.last.entries.get(&path);
    let old = written.and_then(|written| written.get(KEY));
    let mut found = table.ours(&settings, agent.id).map_err(refuse)?;
    let had_one = !found.is_empty();
    // Without a record, an entry that starts Mytopus for this agent counts as ours.
    let untouched = |now: &Value| old.is_none_or(|old| holds(now, old));
    let mut record = goal.clone();
    if let Some(goal) = &goal {
        // One entry is enough: the one that is as wanted, or else one that nobody changed.
        let ready = found.iter().position(|(_, now)| holds(now, goal));
        let keep = ready.or_else(|| found.iter().position(|(_, now)| untouched(now)));
        if let Some(keep) = keep {
            let (spot, _) = found.remove(keep);
            update(&mut settings, &table.path(spot), old, goal).map_err(refuse)?;
        } else if found.is_empty() {
            table.add(&mut settings, goal).map_err(refuse)?;
        } else {
            draft.note(format!(
                "You changed the Mytopus start note in {}, so Mytopus leaves it as it is.",
                agent.name
            ));
            record = old.cloned();
            found.clear();
        }
    }
    // Without Mytopus, they are of no use, whatever the person changed in them. From the last to
    // the first, because removing one moves those behind it.
    for (spot, _) in found.into_iter().rev() {
        table.remove(&mut settings, spot).map_err(refuse)?;
    }
    table.tidy(&mut settings).map_err(refuse)?;
    let why = match (had_one, record.is_some()) {
        (false, _) => format!("Shows your open tasks when a chat starts in {}", agent.name),
        (true, true) => format!("Updates the start note in {}", agent.name),
        (true, false) => format!("Removes the start note from {}", agent.name),
    };
    let entry = record.map(|entry| (KEY.to_owned(), entry));
    draft.set_entries(&path, is_start_note, entry);
    draft.save(&path, data, &settings, why);
    Ok(())
}

fn goal(draft: &mut Draft, table: &Hook, program: &Path) -> Result<Option<Value>, AgentError> {
    let program = program_text(program)?;
    let windows = draft.machine.os == Os::Windows;
    let args = args(draft.agent.id);
    let Some(line) = line(table.runner, windows, program, &args) else {
        draft.note(format!(
            "The start note was left out in {}, because the folder of the Mytopus program has a \
             sign in its name that does not work there.",
            draft.agent.name
        ));
        return Ok(None);
    };
    Ok(Some((table.entry)(&Start {
        program: program.to_owned(),
        args,
        line,
        windows,
    })))
}

/// The command as one line. The path is only written in a special way if it needs that, because
/// then it does not matter which shell reads the line. `None` if there is no safe way.
fn line(runner: Runner, windows: bool, program: &str, args: &[String]) -> Option<String> {
    let is_plain = |letter: char| {
        letter.is_alphanumeric()
            || matches!(letter, '/' | '.' | '_' | '-')
            || windows && matches!(letter, '\\' | ':' | '~')
    };
    let program = if runner == Runner::Program || program.chars().all(is_plain) {
        program.to_owned()
    } else if !windows {
        format!("'{}'", program.replace('\'', r"'\''"))
    } else if runner == Runner::PowerShell {
        // PowerShell also takes the typographic ones as quotes.
        let quotes = ['\'', '‘', '’', '‚', '‛'];
        format!("& '{}'", doubled(program, &quotes))
    } else if program.contains(['%', '"']) {
        // `cmd.exe` replaces %NAME% even between quotes.
        return None;
    } else if runner == Runner::CmdWithoutQuotes {
        // `cd` takes the rest of its line as one name, also with spaces in it.
        let (folder, name) = program.rsplit_once('\\')?;
        if !name.chars().all(is_plain) || folder.starts_with(r"\\") {
            return None;
        }
        let signs = ['&', '(', ')', '^', ',', ';', '=', '!', '@'];
        let mut escaped = String::new();
        for letter in folder.chars() {
            if signs.contains(&letter) {
                escaped.push('^');
            }
            escaped.push(letter);
        }
        format!(r"cd /d {escaped}&& .\{name}")
    } else {
        format!("\"{program}\"")
    };
    Some(format!("{program} {}", args.join(" ")))
}

/// The text with each of the signs written twice.
fn doubled(text: &str, signs: &[char]) -> String {
    let twice =
        |letter: char| std::iter::repeat_n(letter, 1 + usize::from(signs.contains(&letter)));
    text.chars().flat_map(twice).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_fits_the_shell() {
        let args = args("codex");
        let line = |runner, windows, program| line(runner, windows, program, &args);
        for runner in [Runner::Cmd, Runner::CmdWithoutQuotes, Runner::PowerShell] {
            for (windows, program, start) in [
                (false, "/usr/bin/mytopus", "/usr/bin/mytopus"),
                (false, "/Users/Zoë/mytopus", "/Users/Zoë/mytopus"),
                (
                    false,
                    "/My Apps/it's/mytopus",
                    r"'/My Apps/it'\''s/mytopus'",
                ),
                (false, "/a$(x)`y`\\/mytopus", r"'/a$(x)`y`\/mytopus'"),
                (true, r"C:\Users\ali~1\m.exe", r"C:\Users\ali~1\m.exe"),
            ] {
                assert_eq!(
                    line(runner, windows, program).unwrap(),
                    format!("{start} hook codex session-start")
                );
            }
        }
        for (runner, program, start) in [
            (Runner::Cmd, r"C:\My Apps\m.exe", r#""C:\My Apps\m.exe""#),
            (Runner::Cmd, r"C:\a&b^(c)\m.exe", r#""C:\a&b^(c)\m.exe""#),
            (
                Runner::CmdWithoutQuotes,
                r"C:\My Apps\a&b^(c)\m.exe",
                r"cd /d C:\My Apps\a^&b^^^(c^)&& .\m.exe",
            ),
            (
                Runner::PowerShell,
                r"C:\My Apps\m.exe",
                r"& 'C:\My Apps\m.exe'",
            ),
            (
                Runner::PowerShell,
                r"C:\it's ’x’ $y\m.exe",
                r"& 'C:\it''s ’’x’’ $y\m.exe'",
            ),
        ] {
            assert_eq!(
                line(runner, true, program).unwrap(),
                format!("{start} hook codex session-start")
            );
        }
        assert_eq!(line(Runner::Cmd, true, r"C:\100%\m.exe"), None);
        assert!(line(Runner::PowerShell, true, r"C:\100%\m.exe").is_some());
        assert!(line(Runner::Program, true, r"C:\100%\m.exe").is_some());
        let share = r"\\server\my share\m.exe";
        assert_eq!(line(Runner::CmdWithoutQuotes, true, share), None);
        assert!(line(Runner::Cmd, true, share).is_some());
    }

    #[test]
    fn knows_its_own_entries() {
        for (entry, ours) in [
            (
                json!({"command": "/x/mytopus hook codex session-start"}),
                true,
            ),
            (
                json!({"bash": "'/x y/mytopus' hook codex session-start\n"}),
                true,
            ),
            (
                json!({"command": "/x", "args": ["hook", "codex", "session-start"]}),
                true,
            ),
            (
                json!({"command": "/x", "args": ["hook", "cursor", "session-start"]}),
                false,
            ),
            (
                json!({"command": "/x/mytopus hook cursor session-start"}),
                false,
            ),
            (json!({"command": "echo codex"}), false),
            (json!({"command": 3, "args": "hook"}), false),
            (json!(null), false),
        ] {
            assert_eq!(starts_us(&entry, "codex"), ours, "{entry}");
        }
    }

    #[test]
    fn long_notes_are_cut_after_a_line() {
        assert_eq!(shorten("short"), "short");
        let lines = "ein Wort ü\n".repeat(2_000);
        let cut = shorten(&lines);
        assert!(cut.len() <= LONGEST_NOTE && cut.len() > LONGEST_NOTE - 20);
        assert!(cut.ends_with("Wort ü"));
        let one_line = "语".repeat(5_000);
        assert_eq!(shorten(&one_line).len() / 3, LONGEST_NOTE / 3);
    }
}
