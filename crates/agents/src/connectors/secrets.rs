//! Logins of tool connections. Mytopus never keeps one together with the connection. It keeps a
//! label such as `github/GITHUB_TOKEN`, and each computer has the login itself in its own
//! keychain.
//!
//! A login that is a whole setting is a [`Setting::Secret`]. One inside of a longer text, such as a
//! web address, stands in that text as `${secret:github/GITHUB_TOKEN}`.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Setting, Tool, Transport};

pub(crate) const OPEN: &str = "${secret:";
const CLOSE: char = '}';

pub(crate) fn label(tool: &str, name: &str) -> String {
    // The sign that ends a label can't be a part of it.
    format!("{tool}/{name}").replace(CLOSE, "")
}

pub(crate) fn placeholder(tool: &str, name: &str) -> String {
    format!("{OPEN}{}{CLOSE}", label(tool, name))
}

/// The labels of all logins that a tool needs.
pub fn labels(tool: &Tool) -> BTreeSet<String> {
    let mut labels = BTreeSet::new();
    let mut note = |label: &str| {
        labels.insert(label.to_owned());
        Some(String::new())
    };
    // Nothing is missing, because each label gets a text.
    let _ = each_text(tool, &mut note);
    labels
}

/// A tool connection with everything filled in, ready to be used. It can't be printed, and it must
/// never be written to a file.
#[derive(Clone, PartialEq, Eq)]
pub enum Ready {
    Program {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Web {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

/// Fills in the logins. `login` looks one up by its label. The error is the label of a login that
/// is missing, or that belongs to another tool: a tool only ever gets its own.
pub fn fill_in(tool: &Tool, login: impl Fn(&str) -> Option<String>) -> Result<Ready, String> {
    let own = format!("{}/", tool.name);
    each_text(tool, &mut |label| {
        login(label).filter(|_| label.starts_with(&own))
    })
}

type Lookup<'a> = &'a mut dyn FnMut(&str) -> Option<String>;

fn each_text(tool: &Tool, login: Lookup) -> Result<Ready, String> {
    Ok(match &tool.transport {
        Transport::Stdio { command, args, env } => Ready::Program {
            command: fill_text(command, login)?,
            args: args
                .iter()
                .map(|arg| fill_text(arg, login))
                .collect::<Result<_, _>>()?,
            env: fill_settings(env, login)?,
        },
        Transport::Http { url, headers } => Ready::Web {
            url: fill_text(url, login)?,
            headers: fill_settings(headers, login)?,
        },
    })
}

fn fill_settings(
    settings: &BTreeMap<String, Setting>,
    login: Lookup,
) -> Result<BTreeMap<String, String>, String> {
    let fill = |(name, setting): (&String, &Setting)| {
        let text = match setting {
            Setting::Plain(text) => fill_text(text, login)?,
            Setting::Secret(label) => login(label).ok_or_else(|| label.clone())?,
        };
        Ok((name.clone(), text))
    };
    settings.iter().map(fill).collect()
}

fn fill_text(text: &str, login: Lookup) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(OPEN) {
        let Some((label, after)) = after.split_once(CLOSE) else {
            break;
        };
        out.push_str(before);
        out.push_str(&login(label).ok_or_else(|| label.to_owned())?);
        rest = after;
    }
    // A sign without a label behind it is just text.
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::logins::read_tool;
    use super::*;
    use serde_json::json;

    #[test]
    fn logins_are_filled_in_again() {
        let entry = json!({
            "command": "npx",
            "args": ["--key=abc", "https://me:pw@example.com"],
            "env": {"A_TOKEN": "x", "B": "1"},
        });
        let tool = read_tool("t", &entry).unwrap();
        let wanted = ["t/A_TOKEN", "t/key", "t/login"].map(str::to_owned);
        assert_eq!(labels(&tool), BTreeSet::from(wanted));
        let ready = fill_in(&tool, |label| Some(format!("<{label}>")));
        let expected = Ready::Program {
            command: "npx".into(),
            args: vec![
                "--key=<t/key>".into(),
                "https://<t/login>@example.com".into(),
            ],
            env: BTreeMap::from([
                ("A_TOKEN".into(), "<t/A_TOKEN>".into()),
                ("B".into(), "1".into()),
            ]),
        };
        assert!(ready == Ok(expected));
        let missing = fill_in(&tool, |label| (label != "t/key").then(String::new));
        assert!(missing == Err("t/key".to_owned()));
    }

    #[test]
    fn a_tool_only_gets_its_own_logins() {
        for (url, headers) in [
            ("https://example.com/${secret:b/TOKEN}", BTreeMap::new()),
            (
                "https://example.com",
                BTreeMap::from([("X".to_owned(), Setting::Secret("b/TOKEN".into()))]),
            ),
        ] {
            let tool = Tool {
                name: "a".into(),
                transport: Transport::Http {
                    url: url.into(),
                    headers,
                },
            };
            assert!(fill_in(&tool, |_| Some("x".into())) == Err("b/TOKEN".to_owned()));
        }
    }

    #[test]
    fn a_login_is_not_searched_for_labels() {
        let tool = read_tool("t", &json!({"command": "x", "args": ["--key=1"]})).unwrap();
        let ready = fill_in(&tool, |_| Some("${secret:t/key}".into()));
        let expected = Ready::Program {
            command: "x".into(),
            args: vec!["--key=${secret:t/key}".into()],
            env: BTreeMap::new(),
        };
        assert!(ready == Ok(expected));
    }

    #[test]
    fn odd_texts_stay() {
        for text in ["${secret:", "${secret:t/x", "a}b", "${x}"] {
            let mut none = |_: &str| None;
            assert_eq!(fill_text(text, &mut none).unwrap(), text);
        }
    }
}
