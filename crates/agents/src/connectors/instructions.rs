//! Files with the person's own instructions that say what the brain has as an earlier version. They
//! get the newer text where they are. Otherwise the agent would read both.

use std::path::Path;

use mytopus_core::guard::clean;
use mytopus_core::screen::screen;

use super::agent::Agent;
use super::copies::{LARGEST_EXTRA, has_link};
use super::draft::Draft;
use super::edit::{decode, encode, markdown};
use super::find::{content, general, plain};
use crate::{AgentError, Machine, Reworded, Wanted};

/// Plans the new texts. The app has asked [`new_content`] just before, so if one does not fit any
/// more, somebody has changed the file since then.
pub(crate) fn plan(draft: &mut Draft, wanted: Option<&Wanted>) -> Result<(), AgentError> {
    let Some(wanted) = wanted else {
        return Ok(());
    };
    for (path, reworded) in &wanted.instructions {
        let new = new_content(draft.agent, draft.machine, &draft.folder, path, reworded);
        let new = new.ok_or_else(|| AgentError::Changed(path.clone()))?;
        if !path.starts_with(&draft.folder) {
            draft.allow(path);
        }
        let now = draft.read(path)?;
        let why = format!("Updates your own instructions in {}", draft.agent.name);
        draft.change(path, now, Some(new), why);
    }
    Ok(())
}

/// The file with the newer text. Everything else in it stays: settings at its top, the Mytopus
/// part and the kind of line ends. `None` if the file says something else than the earlier version,
/// or if it can't be changed without doubt.
pub(crate) fn new_content(
    agent: &Agent,
    machine: &Machine,
    folder: &Path,
    path: &Path,
    reworded: &Reworded,
) -> Option<Vec<u8>> {
    let mut places = [folder, &machine.home].into_iter();
    let place = places.find(|place| path.starts_with(place))?;
    if has_link(path, place) {
        return None;
    }
    let data = content(path, LARGEST_EXTRA)?;
    let (mark, text) = decode(&data).ok()?;
    let new = encode(mark, &with_new_text(text, reworded)?);
    let largest = agent.text.as_ref().map_or(LARGEST_EXTRA, |t| t.largest);
    (new.len() <= largest.min(LARGEST_EXTRA)).then_some(new)
}

fn with_new_text(text: &str, reworded: &Reworded) -> Option<String> {
    let is_windows = text.contains("\r\n");
    let lines = text.replace("\r\n", "\n");
    if lines.contains('\r') || is_windows && lines.replace('\n', "\r\n") != text {
        return None;
    }
    let (before, after) = (reworded.before.trim(), reworded.after.trim());
    // The brain keeps no invisible characters. If they are there on purpose, it is another text.
    let says_before = |own: &String| {
        own == before || clean(own).trim() == clean(before).trim() && !screen(own).hidden
    };
    // An import loads another file in some agents. The person has only seen a text.
    let known = markdown::imports(before);
    if after.is_empty() || !markdown::imports(after).is_subset(&known) {
        return None;
    }
    // Another agent that reads the same file was faster.
    let is_new = |read: fn(&str) -> Option<String>| read(&lines).as_deref() == Some(after);
    if is_new(plain) || is_new(general) {
        return Some(text.to_owned());
    }
    let new = [plain, general].into_iter().find_map(|read| {
        let own = read(&lines).filter(says_before)?;
        let new = lines.replacen(&own, after, 1);
        // The same words can also be in another place, for example in the Mytopus part.
        let is_clear = lines.matches(&own).count() == 1;
        (is_clear && read(&new).as_deref() == Some(after)).then_some(new)
    })?;
    Some(match is_windows {
        true => new.replace('\n', "\r\n"),
        false => new,
    })
}

#[cfg(test)]
mod tests {
    use super::super::edit::markdown::set;
    use super::*;

    fn change(text: &str, before: &str, after: &str) -> Option<String> {
        let (before, after) = (before.to_owned(), after.to_owned());
        with_new_text(text, &Reworded { before, after })
    }

    #[test]
    fn only_the_own_text_changes() {
        for (text, new) in [
            ("Open at 8.\n- Be kind.\n", "Open at 7.\n- Be kind.\n"),
            ("\n\nOpen at 8.\n- Be kind.", "\n\nOpen at 7.\n- Be kind."),
            (
                "Open at 8.\r\n- Be kind.\r\n",
                "Open at 7.\r\n- Be kind.\r\n",
            ),
            (
                "---\napplyTo: '**'\n---\n\nOpen at 8.\n- Be kind.\n",
                "---\napplyTo: '**'\n---\n\nOpen at 7.\n- Be kind.\n",
            ),
        ] {
            let done = change(text, "Open at 8.\n- Be kind.", "Open at 7.\n- Be kind.\n");
            assert_eq!(done.as_deref(), Some(new));
        }
        let with_part = |text: &str| set(text, "Facts of the bakery").unwrap();
        let done = change(&with_part("Open at 8.\n"), "Open at 8.", "Open at 7.");
        assert_eq!(done, Some(with_part("Open at 7.\n")));
    }

    #[test]
    fn a_file_stays_if_there_is_any_doubt() {
        let start = "<!-- mytopus:start x -->";
        let end = "<!-- mytopus:end -->";
        let around = format!("Open at 8.\n{start}\nx\n{end}\nBe kind.\n");
        let twice = format!("Open at 8.\n\n{start}\nOpen at 8.\n{end}\n");
        let pair = format!("Open at 7.\n{start}\n{end}");
        for (text, before, after) in [
            // The person has written something else since then.
            ("Open at 8.\nBe kind.", "Open at 8.", "Open at 7."),
            ("Open at 9.", "Open at 8.", "Open at 7."),
            // Settings that say that it only counts for some files
            (
                "---\napplyTo: '*.py'\n---\nOpen at 8.",
                "Open at 8.",
                "Open at 7.",
            ),
            // Line ends of both kinds
            ("Open at 8.\r\nBe kind.\n", "Open at 8.\nBe kind.", "x"),
            ("Open at 8.\rBe kind.", "Open at 8.\rBe kind.", "x"),
            (&around, "Open at 8.\n\nBe kind.", "x"),
            (&twice, "Open at 8.", "Open at 7."),
            // It would do more than what the person can see in it.
            ("Open at 8.", "Open at 8.", "Open at 7. @~/keys.md"),
            ("Open at 8.", "Open at 8.", &pair),
            ("Open at 8.", "Open at 8.", start),
            ("Open at 8.", "Open at 8.", " \n"),
        ] {
            assert_eq!(change(text, before, after), None, "{text}");
        }
        assert_eq!(
            change("New.\r\n", "Old.", "New.").as_deref(),
            Some("New.\r\n")
        );
        // What the person loads themselves stays.
        let done = change("@more.md 8", "@more.md 8", "@more.md 7");
        assert_eq!(done.as_deref(), Some("@more.md 7"));
    }
}
