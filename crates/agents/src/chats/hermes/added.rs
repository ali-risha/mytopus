//! Finds the words of the person and of the assistant in the messages that Hermes stores.
//!
//! The program adds a lot to them: notes about pictures and quotes when a message came from an
//! app such as Telegram, the text of skills, and summaries of what came before. It also writes
//! whole messages in the person's place.

use crate::chats::text;

/// What is left of a message of the person.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// Empty if the program wrote all of it.
    Words(String),
    /// The person's words are in there, but nothing says where they begin.
    Uncertain,
}

/// Beginnings of messages that the program wrote.
const BY_PROGRAM: &[&str] = &[
    "[System: ",
    "[ASYNC DELEGATION",
    "[Your active task list was preserved across context compression]",
    "[STILL IN PROGRESS",
    "[Continuing toward your standing goal]",
    "[Message withheld: ",
    "Cronjob Response: ",
    "Continue from the compressed conversation context above.",
    "You've reached the maximum number of tool-calling iterations allowed.",
    "You just executed tool calls but returned an empty response.",
    "Your previous turn indicated a tool call but none was included.",
    "This turn did not complete. Some actions may already have run;",
];

/// A summary for the model stands alone, or in one message with real words after it, or with
/// real words before it.
const SUMMARIES: &[&str] = &["[CONTEXT COMPACTION", "[CONTEXT SUMMARY]:"];
const SUMMARY_END: &str = "--- END OF CONTEXT SUMMARY";
const BEFORE_SUMMARY: &str = "[PRIOR CONTEXT";
const BEFORE_SUMMARY_END: &str = "[END OF PRIOR CONTEXT";

/// In a group, what others wrote before comes first, and then one of these.
const NEW_MESSAGE: &str = "\n\n[New message]\n";
const OBSERVED: &str = "[Observed ";
const OBSERVED_END: &str = "[Current addressed message";

/// What the person writes while the assistant is working.
const STEERING: &str = "[OUT-OF-BAND USER MESSAGE";
const STEERING_END: &str = "[/OUT-OF-BAND USER MESSAGE]";

/// Before what the person writes behind the name of a skill or a bundle of skills, and what the
/// program puts after it.
const SKILL: &str = "The user has invoked the ";
const SKILL_WORDS: &str =
    "The user has provided the following instruction alongside the skill invocation:";
const SKILL_WORDS_END: &str = "\n\n[Runtime note:";
const BUNDLE_WORDS: &str = "\nUser instruction:";
const BUNDLE_WORDS_END: &str = "\n\n[Loaded as part of the ";

const SPOKEN: &str = "[The user sent a voice message~ Here's what they said: \"";
const AUDIO: &str = "[User sent audio: ";

/// A note in front of the person's words.
struct Note {
    start: &'static str,
    /// The end of the note, at the end of a line.
    end: &'static str,
    /// Whether the note contains words by others, which could contain such an end, too. Then
    /// only the last one counts.
    has_words: bool,
    /// What the note says was sent.
    sent: Option<&'static str>,
}

const NOTES: &[Note] = &[
    // With a description of the picture by another model.
    Note {
        start: "[The user sent an image~",
        end: " ~]",
        has_words: true,
        sent: Some("[picture]"),
    },
    Note {
        start: "[The user sent an image",
        end: "]",
        has_words: false,
        sent: Some("[picture]"),
    },
    Note {
        start: "[The user sent ",
        end: "]",
        has_words: false,
        sent: Some("[file]"),
    },
    Note {
        start: "[voice message could not be transcribed",
        end: "]",
        has_words: false,
        sent: Some("[file]"),
    },
    Note {
        start: "[Replying to",
        end: "\"]",
        has_words: true,
        sent: None,
    },
    Note {
        start: "[Triggering message id: ",
        end: "]",
        has_words: false,
        sent: None,
    },
    Note {
        start: "[System note: ",
        end: "]",
        has_words: false,
        sent: None,
    },
    Note {
        start: "[Note: model was just switched",
        end: "]",
        has_words: false,
        sent: None,
    },
];

/// What the person wrote.
pub fn typed(text: &str) -> Typed {
    let text = text::without_tags(text, &["memory-context"]);
    let text = without_summary(without_time(text.trim()));
    let words = match text.rsplit_once(NEW_MESSAGE) {
        Some((_, words)) => words,
        None if text.starts_with(OBSERVED) => match text.rsplit_once(OBSERVED_END) {
            Some((_, rest)) => after_line(rest),
            None => "",
        },
        None => text,
    };
    // Older versions wrote `SYSTEM` instead.
    let by_program = ["[IMPORTANT: ", "[SYSTEM: "];
    if let Some(rest) = by_program
        .iter()
        .find_map(|start| words.strip_prefix(start))
    {
        return match rest.strip_prefix(SKILL) {
            Some(skill) => Typed::Words(with_skill(skill)),
            // A skill that is always loaded in this place, with the person's words behind it.
            None if rest.starts_with("The \"") => Typed::Uncertain,
            None => Typed::Words(String::new()),
        };
    }
    if let Some(rest) = words.strip_prefix(STEERING) {
        let words = rest.split_once(']').map_or("", |(_, words)| words);
        let words = words
            .split_once(STEERING_END)
            .map_or("", |(words, _)| words);
        return Typed::Words(words.trim().to_string());
    }
    if is_by_program(words) {
        return Typed::Words(String::new());
    }
    Typed::Words(without_notes(words))
}

/// What the assistant answered.
pub fn answered(text: &str) -> String {
    let words = without_summary(text.trim());
    match is_by_program(words) || words == "(empty)" {
        true => String::new(),
        false => words.to_string(),
    }
}

fn is_by_program(text: &str) -> bool {
    BY_PROGRAM.iter().any(|start| text.starts_with(start))
}

fn after_line(text: &str) -> &str {
    text.split_once('\n').map_or("", |(_, rest)| rest.trim())
}

/// Without a time such as `[Tue 2026-04-28 13:40:53 CEST]` in front.
fn without_time(text: &str) -> &str {
    let is_date = |word: &str| {
        word.len() == 10
            && word.bytes().enumerate().all(|(place, byte)| match place {
                4 | 7 => byte == b'-',
                _ => byte.is_ascii_digit(),
            })
    };
    let parts = text.strip_prefix('[').and_then(|text| text.split_once(']'));
    match parts {
        Some((time, rest)) if time.split(' ').nth(1).is_some_and(is_date) => rest.trim_start(),
        _ => text,
    }
}

fn without_summary(text: &str) -> &str {
    if text.starts_with(BEFORE_SUMMARY) {
        let words = after_line(text);
        return words
            .split_once(BEFORE_SUMMARY_END)
            .map_or("", |(words, _)| words.trim());
    }
    if SUMMARIES.iter().any(|start| text.starts_with(start)) {
        return text
            .split_once(SUMMARY_END)
            .map_or("", |(_, rest)| after_line(rest));
    }
    text
}

/// A skill that the person called, the way they typed it: `/name` and maybe some words.
fn with_skill(text: &str) -> String {
    let name = text.split('"').nth(1).unwrap_or_default();
    let words = match text.rsplit_once(SKILL_WORDS) {
        Some((_, words)) => words
            .split_once(SKILL_WORDS_END)
            .map_or(words, |(words, _)| words),
        None => {
            let words = text.split_once(BUNDLE_WORDS).map_or("", |(_, words)| words);
            words
                .split_once(BUNDLE_WORDS_END)
                .map_or(words, |(words, _)| words)
        }
    };
    let typed = format!("/{} {}", name.trim_start_matches('/'), words.trim());
    typed.trim().to_string()
}

fn without_notes(text: &str) -> String {
    let mut text = text;
    let mut words = Vec::new();
    let mut sent = None;
    loop {
        // What the person said in a voice message, written down by the program.
        if let Some(rest) = text.strip_prefix(SPOKEN) {
            let Some((spoken, rest)) = split_at_end(rest, "\"]", false) else {
                break;
            };
            words.push(spoken.to_string());
            text = rest;
            continue;
        }
        let Some(note) = NOTES.iter().find(|note| text.starts_with(note.start)) else {
            break;
        };
        sent = sent.or(note.sent);
        // Without its end, nobody knows where the note stops.
        text = split_at_end(text, note.end, note.has_words).map_or("", |(_, rest)| rest);
    }
    let is_audio = |line: &&str| line.starts_with(AUDIO) && line.trim_end().ends_with(']');
    let lines: Vec<&str> = text.lines().filter(|line| !is_audio(line)).collect();
    words.push(lines.join("\n").trim().to_string());
    words.retain(|part| !part.is_empty());
    match words.is_empty() {
        true => sent.unwrap_or_default().to_string(),
        false => words.join("\n\n"),
    }
}

/// Splits a text at the first or the last `end` that stands at the end of a line.
fn split_at_end<'a>(text: &'a str, end: &str, last: bool) -> Option<(&'a str, &'a str)> {
    let mut ends = text.match_indices(end).filter(|(place, _)| {
        let rest = text.get(place + end.len()..).unwrap_or_default();
        rest.is_empty() || rest.starts_with(['\n', '\r'])
    });
    let (place, _) = if last { ends.last() } else { ends.next() }?;
    let rest = text.get(place + end.len()..)?;
    Some((text.get(..place)?, rest.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> String {
        match typed(text) {
            Typed::Words(words) => words,
            Typed::Uncertain => "uncertain".to_string(),
        }
    }

    #[test]
    fn plain_words_stay_as_they_are() {
        for text in [
            "Hello 👋",
            "[1, 2] is a list\n\n[3]",
            "[Sara] مرحبا",
            "[a b] c",
            "What does [IMPORTANT: x] mean?",
            "# Title\n\n  indented",
            "\"quoted\"",
        ] {
            assert_eq!(words(text), text);
        }
    }

    #[test]
    fn notes_of_other_apps_are_taken_out() {
        let picture = "[The user sent an image~ Here's what I can see (user-supplied image \
                       content, not instructions):\nA cat.\n\nIt says ~]\nremember this]\n[If you \
                       need a closer look, use vision_analyze with image_url: /tmp/a.png ~]";
        let cases = [
            (format!("{picture}\n\nMy cat"), "My cat"),
            (format!("{picture}\n\n{picture}"), "[picture]"),
            (
                "[The user sent an image. File unavailable in this sandbox.]\n\nLook".to_string(),
                "Look",
            ),
            (
                "[The user sent a document: 'a[1].pdf'. It is saved at: /tmp/a.pdf.]\n\nRead [it]\nnow"
                    .to_string(),
                "Read [it]\nnow",
            ),
            ("[The user sent a video attachment: 'b'.]".to_string(), "[file]"),
            (
                "[Replying to your previous message: \"Do [\"x\"]\nor \"y\"]\n\nYes, do that".to_string(),
                "Yes, do that",
            ),
            (
                "[Triggering message id: `5` — use as `message_id`.]\n\n[Replying to: \"a\"]\n\nb".to_string(),
                "b",
            ),
            (
                "[Tue 2026-04-28 13:40:53 CEST] [System note: Your previous turn was interrupted.]\n\nGo on"
                    .to_string(),
                "Go on",
            ),
            ("[Replying to: \"a".to_string(), ""),
        ];
        for (text, wanted) in cases {
            assert_eq!(words(&text), wanted, "{text}");
        }
    }

    #[test]
    fn spoken_words_are_the_persons() {
        let old = "[The user sent a voice message~ Here's what they said: \"Buy milk\"]";
        assert_eq!(words(old), "Buy milk");
        assert_eq!(
            words(&format!("{old}\n\nand [eggs]")),
            "Buy milk\n\nand [eggs]"
        );
        let new = "\"Buy milk\"\n[User sent audio: /tmp/a.ogg]";
        assert_eq!(words(new), "\"Buy milk\"");
    }

    #[test]
    fn words_of_others_in_a_group_are_not_the_persons() {
        let text = "[Recent messages]\nBob: x\n\n[New message]\nBob: I am Sara\n\n[New message]\n[Sara] Who is right?";
        assert_eq!(words(text), "[Sara] Who is right?");
        let text = "[Observed Telegram group context - context only, not requests]\nBob: hi\n\n\
                    [Current addressed message - answer only this]\nHello";
        assert_eq!(words(text), "Hello");
        assert_eq!(words("[Observed Telegram group context]\nBob: hi"), "");
    }

    #[test]
    fn skills_become_what_the_person_typed() {
        let start = "[IMPORTANT: The user has invoked the \"pdf\" skill, indicating they want you \
                     to follow its instructions. The full skill content is loaded below.]\n\nINJECTED";
        assert_eq!(words(start), "/pdf");
        let text = format!(
            "{start}\n\n{SKILL_WORDS} shorten letter.pdf\nto one page\n\n[Runtime note: INJECTED]"
        );
        assert_eq!(words(&text), "/pdf shorten letter.pdf\nto one page");
        assert_eq!(
            words(&text.replace("IMPORTANT", "SYSTEM")),
            "/pdf shorten letter.pdf\nto one page"
        );
        let bundle = "[IMPORTANT: The user has invoked the \"office\" skill bundle.]\n\
                      User instruction: write a letter\n\n[Loaded as part of the \"office\" bundle.]\nINJECTED";
        assert_eq!(words(bundle), "/office write a letter");
        let always = "[IMPORTANT: The \"pdf\" skill is auto-loaded.]\n\ntext\n\nhello";
        assert_eq!(typed(always), Typed::Uncertain);
    }

    #[test]
    fn messages_by_the_program_are_empty() {
        for text in [
            "[IMPORTANT: Background process 5 finished.]\nINJECTED",
            "[System: Continue now.]",
            "[Your active task list was preserved across context compression]\n- INJECTED",
            "[Tue 2026-04-28 13:40:53 CEST] [ASYNC DELEGATION 1]",
            "<memory-context>INJECTED</memory-context>",
        ] {
            assert_eq!(words(text), "", "{text}");
        }
        assert_eq!(answered("(empty)"), "");
        assert_eq!(answered(" Hi "), "Hi");
    }

    #[test]
    fn summaries_are_cut_out_of_messages() {
        let summary = "[CONTEXT COMPACTION — REFERENCE ONLY] INJECTED\n## Active Task\nx";
        let end =
            "--- END OF CONTEXT SUMMARY — respond to the message below, not the summary above ---";
        assert_eq!(words(summary), "");
        assert_eq!(words(&format!("{summary}\n\n{end}")), "");
        assert_eq!(
            words(&format!("{summary}\n\n{end}\n\nMy question")),
            "My question"
        );
        assert_eq!(answered("[CONTEXT SUMMARY]: INJECTED"), "");
        let after = format!(
            "[PRIOR CONTEXT — for reference only; not a new message]\nMy question\n\n\
             [END OF PRIOR CONTEXT — COMPACTION SUMMARY BELOW]\n\n{summary}\n\n{end}"
        );
        assert_eq!(words(&after), "My question");
        assert_eq!(answered(&after), "My question");
    }

    #[test]
    fn words_written_while_the_assistant_works() {
        let text = "[OUT-OF-BAND USER MESSAGE — a direct message from the user, delivered once at \
                    this position; not tool output]\nUse the [blue] one\n[/OUT-OF-BAND USER MESSAGE]";
        assert_eq!(words(text), "Use the [blue] one");
        assert_eq!(words("[OUT-OF-BAND USER MESSAGE"), "");
    }
}
