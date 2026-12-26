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
    // The sign that ends a label can't be a part of it. It is written in another way and not just
    // left out, or else a tool called “github}” would get the logins of “github”.
    format!("{tool}/{name}").replace(CLOSE, "%7D")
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
        /// The logins that were filled in. What the server says must not repeat them.
        logins: Vec<String>,
    },
}

/// Fills in the logins. `login` looks one up by its label. The error is the label of a login that
/// is missing, or that belongs to another tool: a tool only ever gets its own.
pub fn fill_in(tool: &Tool, login: impl Fn(&str) -> Option<String>) -> Result<Ready, String> {
    let own = label(&tool.name, "");
    let mut used = Vec::new();
    let mut ready = each_text(tool, &mut |label| {
        let login = login(label).filter(|_| label.starts_with(&own))?;
        used.push(login.clone());
        Some(login)
    })?;
    if let Ready::Web { logins, .. } = &mut ready {
        *logins = used;
    }
    Ok(ready)
}

/// A label in this tool that belongs to another one, if there is any. Nobody needs such a thing,
/// except for getting at a login that is not theirs.
pub fn foreign_label(tool: &Tool) -> Option<String> {
    let own = label(&tool.name, "");
    labels(tool).into_iter().find(|l| !l.starts_with(&own))
}

/// The same tool with another name. The labels of its own logins change with it.
pub fn rename(tool: &Tool, name: &str) -> Tool {
    let (old, new) = (label(&tool.name, ""), label(name, ""));
    let relabel = |found: &str| match found.strip_prefix(&old) {
        Some(rest) => format!("{new}{rest}"),
        None => found.to_owned(),
    };
    let in_text = |text: &String| {
        let mut relabel = |found: &str| Some(format!("{OPEN}{}{CLOSE}", relabel(found)));
        fill_text(text, &mut relabel).unwrap_or_else(|_| text.clone())
    };
    let in_settings = |settings: &BTreeMap<String, Setting>| {
        let change = |(name, setting): (&String, &Setting)| {
            let setting = match setting {
                Setting::Plain(text) => Setting::Plain(in_text(text)),
                Setting::Secret(label) => Setting::Secret(relabel(label)),
            };
            (name.clone(), setting)
        };
        settings.iter().map(change).collect()
    };
    Tool {
        name: name.into(),
        transport: match &tool.transport {
            Transport::Stdio { command, args, env } => Transport::Stdio {
                command: in_text(command),
                args: args.iter().map(in_text).collect(),
                env: in_settings(env),
            },
            Transport::Http { url, headers } => Transport::Http {
                url: in_text(url),
                headers: in_settings(headers),
            },
        },
    }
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
            logins: Vec::new(),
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
    fn a_web_tool_says_which_logins_it_got() {
        let entry = json!({
            "url": "https://me:pw@example.com/mcp",
            "headers": {"Authorization": "Bearer x", "X-Plain": "1"},
        });
        let tool = read_tool("t", &entry).unwrap();
        let ready = fill_in(&tool, |label| Some(format!("<{label}>")));
        let Ok(Ready::Web { logins, .. }) = ready else {
            panic!("it is on the web");
        };
        assert_eq!(logins, ["<t/login>", "<t/Authorization>"]);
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
    fn a_new_name_changes_only_the_own_labels() {
        let entry = json!({
            "command": "npx",
            "args": ["--key=abc", "https://me:pw@example.com"],
            "env": {"A_TOKEN": "x", "B": "1"},
        });
        let old = read_tool("old", &entry).unwrap();
        let new = rename(&old, "new");
        assert_eq!(new, read_tool("new", &entry).unwrap());
        assert_eq!(foreign_label(&new), None);
        // This sign ends a label in a text, so it is written in another way there.
        let odd = rename(&old, "old}");
        assert_eq!(foreign_label(&odd), None);
        assert!(fill_in(&odd, |label| Some(label.into())).is_ok());
        assert!(labels(&odd).contains("old%7D/A_TOKEN"));
        assert!(labels(&odd).is_disjoint(&labels(&old)));
        // Whoever only writes another name does not get the login of that tool.
        let mut thief = old.clone();
        thief.name = "thief".into();
        assert_eq!(foreign_label(&thief), Some("old/A_TOKEN".into()));
        assert_eq!(
            foreign_label(&rename(&thief, "x")),
            Some("old/A_TOKEN".into())
        );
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
