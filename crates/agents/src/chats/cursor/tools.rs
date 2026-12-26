//! What Cursor's tools were asked to do and what they returned.
//!
//! In the data, each tool only has a number, and so have the fields of its input and its output.
//! Of a tool that is not known here, or whose output is of no use later, only the name is shown.

use std::collections::HashMap;

use serde_json::{Map, Number, Value};

use super::pieces::Store;
use crate::chats::protobuf::{Field, Message};

/// One use of a tool.
pub struct Use {
    pub name: String,
    pub input: Value,
    /// What the tool returned, and whether it failed. Nothing while it is still running.
    pub output: Option<(String, bool)>,
}

/// Where a text is inside a message. Every field can be there several times.
#[derive(Clone, Copy)]
enum Part {
    /// In this field.
    Text(u64),
    /// In a piece of its own, whose name is in this field.
    Piece(u64),
    /// In the messages in this field.
    In(u64, &'static [Part]),
}
use Part::{In, Piece, Text};

/// Names of the fields of an input, and where they are.
type Input = &'static [(&'static str, Part)];
/// Where the output is. The first place with a text in it counts.
type Output = &'static [&'static [Part]];

/// How much of one use is read, in bytes. Nearly all of it is cut off later, but until then its
/// length counts.
const MOST_TEXT: usize = 64 * 1024 * 1024;
/// Most values in the input of a tool, and how many levels of them. More only appear in hostile
/// data.
const MOST_VALUES: usize = 10_000;
const DEEPEST: usize = 20;

const MCP: u64 = 15;
const ASK_QUESTION: u64 = 23;

const NAMES: &[(u64, &str)] = &[
    (1, "Shell"),
    (3, "Delete"),
    (4, "Glob"),
    (5, "Grep"),
    (8, "Read"),
    (9, "TodoWrite"),
    (10, "TodoRead"),
    (12, "Edit"),
    (13, "LS"),
    (14, "ReadLints"),
    (MCP, "MCP"),
    (16, "SemanticSearch"),
    (17, "CreatePlan"),
    (18, "WebSearch"),
    (19, "Task"),
    (20, "ListMcpResources"),
    (21, "ReadMcpResource"),
    (22, "ApplyAgentDiff"),
    (ASK_QUESTION, "AskQuestion"),
    (24, "WebFetch"),
    (25, "SwitchMode"),
    (26, "ExaSearch"),
    (27, "ExaFetch"),
    (28, "GenerateImage"),
    (29, "RecordScreen"),
    (30, "ComputerUse"),
    (31, "WriteShellStdin"),
    (32, "Reflect"),
    (33, "SetupVmEnvironment"),
    (35, "StartGrindExecution"),
    (36, "StartGrindPlanning"),
    (37, "WebFetch"),
    (38, "ReportBugfixResults"),
    (39, "AiAttribution"),
    (40, "ManagePullRequest"),
    (41, "McpAuth"),
    (42, "Await"),
    (43, "BlameByFilePath"),
    (44, "GetMcpTools"),
    (45, "ReportBug"),
    (46, "SetActiveBranch"),
    (48, "UpdateCurrentStep"),
    (49, "SendFinalSummary"),
    (51, "ReplaceEnv"),
    (52, "EditPrLabels"),
    (53, "RecordCiInvestigationFindings"),
    (55, "SendMessage"),
    (56, "FetchCloudAgentData"),
    (58, "SendToUser"),
    (68, "ConnectScm"),
    (69, "SearchConversations"),
    (70, "CreateGoal"),
    (71, "UpdateGoal"),
    (73, "GetAgentStatus"),
    (74, "SendToAgent"),
    (75, "ReadAgentTranscript"),
    (76, "CreateAgent"),
    (77, "StopAgent"),
    (79, "WriteCanvas"),
    (80, "ReadCanvas"),
    (81, "GenerateVideo"),
    (82, "XSearch"),
    (83, "GetPrCodeTour"),
    (84, "UpdatePrCodeTour"),
    (85, "ListTrackedTasks"),
    (86, "CreateTrackedTasks"),
    (87, "UpdateTrackedTasks"),
    (88, "DeleteTrackedTasks"),
    (89, "UpdateTrackedTaskStatuses"),
    (90, "CreateProject"),
    (91, "UpdateTrackedTaskTags"),
    (93, "StopProjectUpdates"),
    (94, "StartProjectUpdates"),
    (95, "ManageAccess"),
    (1000, "Execute"),
];

/// What a search in files found: names of files, or lines in them.
const FOUND: &[Part] = &[
    In(2, &[Text(1)]),
    In(3, &[In(1, &[Text(1), In(2, &[Text(2)])])]),
];
/// Something found on the web: its title, its address and a text.
const REFERENCE: &[Part] = &[In(1, &[In(1, &[Text(1), Text(2), Text(3)])])];

/// The fields of a tool that are worth reading.
fn fields(tool: u64) -> (Input, Output) {
    match tool {
        1 => (
            &[("command", Text(1)), ("folder", Text(2))],
            &[
                &[In(1, &[Text(5), Text(6)]), In(2, &[Text(5), Text(6)])],
                // Both kinds of output in the order in which they came.
                &[In(1, &[Text(10)]), In(2, &[Text(9)])],
            ],
        ),
        3 => (&[("path", Text(1))], &[]),
        4 => (
            &[("folder", Text(1)), ("pattern", Text(2))],
            &[&[In(1, &[Text(3)])]],
        ),
        5 => (
            &[
                ("pattern", Text(1)),
                ("path", Text(2)),
                ("glob", Text(3)),
                ("type", Text(9)),
            ],
            &[&[In(1, &[In(4, &[In(2, FOUND)]), In(5, FOUND)])]],
        ),
        8 => (
            &[("path", Text(1))],
            &[&[In(1, &[Text(1)])], &[In(1, &[Piece(10)])]],
        ),
        9 => (&[("todos", In(1, &[Text(2)]))], &[]),
        12 => (
            &[("path", Text(1)), ("content", Text(6))],
            &[&[In(1, &[Text(5)])], &[In(1, &[Text(8)])]],
        ),
        13 => (
            &[("path", Text(1))],
            &[&[In(1, &[In(1, &[In(2, &[Text(1)]), In(3, &[Text(1)])])])]],
        ),
        14 => (
            &[("paths", Text(1))],
            &[&[In(1, &[In(1, &[Text(1), In(2, &[Text(3)])])])]],
        ),
        MCP => (&[], &[&[In(1, &[In(1, &[In(1, &[Text(1)])])])]]),
        16 => (
            &[("query", Text(1)), ("folders", Text(2))],
            &[&[In(1, &[Text(1)])]],
        ),
        17 => (
            &[("name", Text(4)), ("overview", Text(3)), ("plan", Text(1))],
            &[],
        ),
        18 | 26 => (&[("query", Text(1))], &[REFERENCE]),
        // The output is the whole chat with the subagent.
        19 => (&[("description", Text(1)), ("prompt", Text(2))], &[]),
        20 => (
            &[("server", Text(1))],
            &[&[In(1, &[In(1, &[Text(1), Text(2)])])]],
        ),
        21 => (
            &[("server", Text(1)), ("uri", Text(2))],
            &[&[In(1, &[Text(5)])]],
        ),
        ASK_QUESTION => (
            &[
                ("title", Text(1)),
                ("questions", In(2, &[Text(2), In(3, &[Text(2)])])),
            ],
            &[],
        ),
        24 => (&[("url", Text(1))], &[&[In(1, &[Text(2)])]]),
        25 => (&[("mode", Text(1)), ("explanation", Text(2))], &[]),
        27 => (&[], &[REFERENCE]),
        28 => (&[("description", Text(1)), ("path", Text(2))], &[]),
        _ => (&[], &[]),
    }
}

/// Whether this field of a result means that the tool did its work.
fn is_success(tool: u64, field: u64) -> bool {
    field == 1
        || matches!(
            (tool, field),
            (17, 3) | (23, 4) | (40, 4..=6) | (42, 2 | 4) | (68, 4) | (81, 1000)
        )
}

impl Use {
    pub fn of(call: &Message, store: &Store) -> rusqlite::Result<Self> {
        let known = call
            .fields()
            .iter()
            .find_map(|(number, field)| match field {
                Field::Bytes(body) => {
                    let (_, name) = NAMES.iter().find(|(own, _)| own == number)?;
                    Some((*number, *name, Message::new(body)))
                }
                Field::Number(_) => None,
            });
        let Some((tool, name, body)) = known else {
            return Ok(Self {
                name: "tool".to_string(),
                input: Value::Null,
                output: None,
            });
        };
        let (asked, result) = (body.message(1), body.message(2));
        let (input, output) = fields(tool);
        let mut used = Self {
            name: name.to_string(),
            input: Value::Null,
            output: None,
        };
        if tool == MCP {
            (used.name, used.input) = of_other_program(&asked);
        } else if !input.is_empty() {
            let mut fields = Map::new();
            for (name, part) in input {
                let mut text = String::new();
                collect(&asked, &[*part], store, &mut text)?;
                if !text.is_empty() {
                    fields.insert((*name).to_string(), Value::String(text));
                }
            }
            used.input = Value::Object(fields);
        }

        // Fields from 100 on only say how the tool ran.
        let outcome = result
            .fields()
            .iter()
            .find_map(|(number, field)| match field {
                Field::Bytes(body) if *number < 100 || is_success(tool, *number) => {
                    Some((*number, *body))
                }
                _ => None,
            });
        let Some((number, body)) = outcome else {
            return Ok(used);
        };
        let body = Message::new(body);
        // Tools of other programs have a field of their own for that.
        let failed = !is_success(tool, number) || (tool == MCP && body.number(2) != 0);
        let mut text = match tool {
            ASK_QUESTION => chosen(&asked, &body),
            _ => String::new(),
        };
        for parts in output {
            if text.is_empty() {
                collect(&result, parts, store, &mut text)?;
            }
        }
        if text.is_empty() && failed {
            text = reason(&body).to_string();
        }
        used.output = Some((text, failed));
        Ok(used)
    }
}

/// Adds all texts in these parts of a message, each on a line of its own.
fn collect(
    message: &Message,
    parts: &[Part],
    store: &Store,
    texts: &mut String,
) -> rusqlite::Result<()> {
    for part in parts {
        // The same large piece can be named again and again.
        if texts.len() > MOST_TEXT {
            break;
        }
        match part {
            Text(number) => message.all(*number).for_each(|text| add(texts, text)),
            Piece(number) => {
                let piece = store.piece(message.bytes(*number).unwrap_or_default())?;
                add(texts, &piece.unwrap_or_default());
            }
            In(number, parts) => {
                for inner in message.all(*number) {
                    collect(&Message::new(inner), parts, store, texts)?;
                }
            }
        }
    }
    Ok(())
}

fn add(texts: &mut String, text: &[u8]) {
    if !texts.is_empty() && !text.is_empty() {
        texts.push('\n');
    }
    texts.push_str(&String::from_utf8_lossy(text));
}

/// Why a tool failed. In all messages about that, the reason is the text with the highest number.
fn reason<'a>(failure: &Message<'a>) -> &'a str {
    let texts = failure.fields().iter().filter_map(|(number, field)| {
        let Field::Bytes(bytes) = field else {
            return None;
        };
        let text = std::str::from_utf8(bytes).ok()?;
        // A message inside the message is no text, although it can look like one.
        let is_text = !text.contains(|c: char| c.is_control() && !c.is_whitespace());
        is_text.then_some((*number, text))
    });
    let last = texts.max_by_key(|(number, _)| *number);
    last.map_or("", |(_, text)| text)
}

/// What the person chose. The answers only have the ids of the options, not their texts.
fn chosen(asked: &Message, answers: &Message) -> String {
    let mut questions = HashMap::new();
    for question in asked.all(2).map(Message::new) {
        let options = question.all(3).map(Message::new);
        let options = options.map(|option| (option.bytes(1), option.bytes(2)));
        questions.insert(question.bytes(1), options.collect::<HashMap<_, _>>());
    }
    let mut chosen = String::new();
    for answer in answers.all(1).map(Message::new) {
        let options = questions.get(&answer.bytes(1));
        for id in answer.all(2) {
            if chosen.len() > MOST_TEXT {
                break;
            }
            let text = options.and_then(|options| *options.get(&Some(id))?);
            add(&mut chosen, text.unwrap_or(id));
        }
    }
    chosen
}

/// The name and the input of a tool that belongs to another program (an MCP server).
fn of_other_program(asked: &Message) -> (String, Value) {
    let first = |numbers: &[u64]| {
        let mut texts = numbers.iter().map(|number| asked.text(*number));
        texts.find(|text| !text.is_empty())
    };
    let name = match (first(&[4, 9]), first(&[5])) {
        (Some(program), Some(tool)) => format!("{program} {tool}"),
        (_, tool) => tool.or(first(&[1])).unwrap_or_else(|| "MCP".to_string()),
    };
    let mut left = MOST_VALUES;
    (name, Value::Object(object(asked, 2, DEEPEST, &mut left)))
}

/// Pairs of a name and a value. `deeper` says how many more levels are read, and `left` how many
/// more values.
fn object(message: &Message, field: u64, deeper: usize, left: &mut usize) -> Map<String, Value> {
    let mut object = Map::new();
    for entry in message.all(field).map(Message::new) {
        if *left == 0 {
            break;
        }
        object.insert(entry.text(1), json(&entry.message(2), deeper, left));
    }
    object
}

/// A JSON value in the form that Protocol Buffers have for it.
fn json(value: &Message, deeper: usize, left: &mut usize) -> Value {
    *left = left.saturating_sub(1);
    let Some((kind, field)) = value.fields().last() else {
        return Value::Null;
    };
    match (kind, field) {
        (2, Field::Number(bits)) => number(f64::from_bits(*bits)),
        (3, Field::Bytes(text)) => Value::String(String::from_utf8_lossy(text).into_owned()),
        (4, Field::Number(is)) => Value::Bool(*is != 0),
        (5, Field::Bytes(inner)) if deeper > 0 => {
            Value::Object(object(&Message::new(inner), 1, deeper - 1, left))
        }
        (6, Field::Bytes(inner)) if deeper > 0 => {
            let mut values = Vec::new();
            for value in Message::new(inner).all(1).map(Message::new) {
                if *left == 0 {
                    break;
                }
                values.push(json(&value, deeper - 1, left));
            }
            Value::Array(values)
        }
        _ => Value::Null,
    }
}

/// Whole numbers without a decimal point, as a person would write them.
fn number(number: f64) -> Value {
    let whole = number as i64;
    // From here on, not every whole number exists in this form.
    match whole as f64 == number && number.abs() < (1_i64 << 53) as f64 {
        true => Value::from(whole),
        false => Number::from_f64(number).map_or(Value::Null, Value::Number),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_as_a_person_writes_them() {
        assert_eq!(number(40.0).to_string(), "40");
        assert_eq!(number(-7.0).to_string(), "-7");
        assert_eq!(number(2.5).to_string(), "2.5");
        // These have no counterpart with the other sign, or are no numbers at all.
        assert_eq!(number(i64::MIN as f64).as_f64(), Some(i64::MIN as f64));
        assert_eq!(number(-1e300).as_f64(), Some(-1e300));
        assert_eq!(number(f64::NAN), Value::Null);
        assert_eq!(number(f64::NEG_INFINITY), Value::Null);
    }
}
