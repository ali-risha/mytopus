//! Reads tool connections from the settings of agents, with a label in the place of every login.
//! If in doubt, something counts as a login: then the person has to enter it once more on another
//! computer, which is better than a login that travels.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use mytopus_core::screen::screen;
use serde_json::{Map, Value};

use super::secrets::{OPEN, label, placeholder};
use super::tools::command_of;
use crate::{Setting, Tool, Transport};

/// Reads one entry of a settings file, whatever the agent calls its parts. `None` if it says
/// neither which program to start nor where the tool is on the web.
pub(crate) fn read_tool(name: &str, entry: &Value) -> Option<Tool> {
    let text = |key: &str| entry.get(key)?.as_str();
    let env = pairs(entry, ["env", "environment"]);
    let mut reader = Reader {
        tool: name,
        own: env.iter().map(|(name, _)| name.as_str()).collect(),
        unnamed: Vec::new(),
    };
    let transport = if let Some(url) = text("url").or_else(|| text("serverUrl")) {
        let mut headers = reader.settings(&pairs(entry, ["headers", "http_headers"]));
        // Codex can also name the variables that hold the logins.
        let variables = entry.get("env_http_headers").and_then(Value::as_object);
        for header in variables.into_iter().flat_map(Map::keys) {
            headers.insert(header.clone(), Setting::Secret(label(name, header)));
        }
        if let Some(variable) = text("bearer_token_env_var") {
            let login = format!("Bearer {}", placeholder(name, variable));
            headers.insert("Authorization".to_owned(), Setting::Plain(login));
        }
        let url = reader.address(url);
        Transport::Http {
            url: reader.references(&url),
            headers,
        }
    } else {
        let (command, args) = command_of(entry);
        let command = reader.word(&command?);
        Transport::Stdio {
            command: reader.references(&command),
            args: reader.words(&args),
            env: reader.settings(&env),
        }
    };
    Some(Tool {
        name: name.to_owned(),
        transport,
    })
}

/// The settings in the first of these sections that is there, as texts.
fn pairs(entry: &Value, sections: [&str; 2]) -> Vec<(String, String)> {
    let section = sections.iter().find_map(|key| entry.get(key)?.as_object());
    let as_text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        _ => None,
    };
    let pairs = section.into_iter().flatten();
    pairs
        .filter_map(|(name, value)| Some((name.clone(), as_text(value)?)))
        .collect()
}

struct Reader<'a> {
    tool: &'a str,
    /// The variables that the entry itself sets. A `${NAME}` that means one of them can stay.
    own: BTreeSet<&'a str>,
    /// The logins so far that have no name in the settings.
    unnamed: Vec<String>,
}

impl Reader<'_> {
    fn settings(&mut self, pairs: &[(String, String)]) -> BTreeMap<String, Setting> {
        let mut settings = BTreeMap::new();
        for (name, value) in pairs {
            let text = self.value(name, value);
            let setting = if text == placeholder(self.tool, name) {
                Setting::Secret(label(self.tool, name))
            } else {
                Setting::Plain(self.references(&text))
            };
            settings.insert(name.clone(), setting);
        }
        settings
    }

    /// The arguments of a program.
    fn words(&mut self, words: &[String]) -> Vec<String> {
        let mut clean = Vec::new();
        // The option that the next word belongs to.
        let mut option = None;
        for word in words {
            let before = option.take().filter(|_| !word.starts_with('-'));
            let text = match before {
                Some(option) if is_login_name(option) => self.value(option, word),
                _ => self.word(word),
            };
            clean.push(self.references(&text));
            if word.starts_with('-') && !word.contains('=') {
                option = Some(word.trim_start_matches('-'));
            }
        }
        clean
    }

    /// A value with a name: a setting, a header or an option.
    fn value(&mut self, name: &str, value: &str) -> String {
        // The person knows the login, but hardly the word that has to stand in front of it.
        let (scheme, login) = split_scheme(value);
        if self.is_own(login) {
            return value.to_owned();
        }
        if !scheme.is_empty() || is_login(name, login) || !logins_in(value).is_empty() {
            return format!("{scheme}{}", placeholder(self.tool, name));
        }
        self.word(value)
    }

    /// A text without a name, which can hold a login anywhere.
    fn word(&mut self, word: &str) -> String {
        if is_json_with_login(word) {
            return self.unnamed(word);
        }
        let (scheme, login) = split_scheme(word);
        if !scheme.is_empty() {
            return format!("{scheme}{}", self.unnamed(login));
        }
        // `--name=value`, `NAME=value`, `Name: value` and `Name:value`.
        for sign in ["=", ": ", ":"] {
            if let Some((option, value)) = word.split_once(sign)
                && let name = option.trim_start_matches('-')
                && is_name(name)
                && !value.starts_with("//")
            {
                return [option, sign, &self.value(name, value)].concat();
            }
        }
        if starts_with_address(word) {
            return self.address(word);
        }
        let parts = split_line(word);
        if parts.len() > 1 {
            return self.words(&parts).join(" ");
        }
        for quote in ["\"", "'"] {
            let inner = word.strip_prefix(quote);
            if let Some(inner) = inner.and_then(|inner| inner.strip_suffix(quote)) {
                return [quote, &self.word(inner), quote].concat();
            }
        }
        if word.contains("://") {
            return self.address(word);
        }
        if is_login_text(word) {
            return self.unnamed(word);
        }
        word.to_owned()
    }

    /// A web address. Everything but the logins in it stays, so that people can still see where it
    /// leads.
    fn address(&mut self, address: &str) -> String {
        let mut clean = String::new();
        let mut at = 0;
        for (place, name) in logins_in(address) {
            clean.push_str(address.get(at..place.start).unwrap_or_default());
            at = place.end;
            let login = address.get(place).unwrap_or_default();
            clean.push_str(&match name {
                Some(name) => placeholder(self.tool, name),
                None => self.unnamed(login),
            });
        }
        clean.push_str(address.get(at..).unwrap_or_default());
        clean
    }

    /// The label for a login that has no name. A different login gets a different number.
    fn unnamed(&mut self, login: &str) -> String {
        let known = self.unnamed.iter().position(|known| known == login);
        let number = known.unwrap_or_else(|| {
            self.unnamed.push(login.to_owned());
            self.unnamed.len() - 1
        });
        match number {
            0 => placeholder(self.tool, "login"),
            _ => placeholder(self.tool, &format!("login-{}", number + 1)),
        }
    }

    /// Whether a text is just a reference to a variable that the entry sets itself.
    fn is_own(&self, text: &str) -> bool {
        let name = text.strip_prefix("${").and_then(|t| t.strip_suffix('}'));
        name.is_some_and(|name| self.own.contains(name))
    }

    /// Replaces the references to values that only exist on this computer: `${NAME}`, `$NAME`,
    /// `%NAME%`, `${NAME:-other}`, `${env:NAME}`, `{env:NAME}` and `{file:path}`.
    fn references(&self, text: &str) -> String {
        let word = text.strip_prefix('$');
        let word = word.or_else(|| text.strip_prefix('%')?.strip_suffix('%'));
        if let Some(name) = word.filter(|name| is_name(name)) {
            return placeholder(self.tool, name);
        }
        let mut clean = String::new();
        let mut rest = text;
        let next = |rest: &str| {
            let starts = ["${", "{env:", "{file:"].iter();
            starts.filter_map(|start| rest.find(start)).min()
        };
        while let Some((before, after)) = next(rest).and_then(|at| rest.split_at_checked(at)) {
            let Some(end) = after.find('}') else {
                break;
            };
            let (reference, after) = after.split_at(end + 1);
            clean.push_str(before);
            clean.push_str(&self.reference(reference));
            rest = after;
        }
        clean.push_str(rest);
        clean
    }

    fn reference(&self, text: &str) -> String {
        let is_label = text.starts_with(&format!("{OPEN}{}/", self.tool));
        if is_label || self.is_own(text) {
            return text.to_owned();
        }
        let name = text.trim_matches(['$', '{', '}']);
        let name = ["env:", "input:"]
            .iter()
            .find_map(|start| name.strip_prefix(start))
            .unwrap_or(name);
        let name = name.split(":-").next().unwrap_or(name);
        placeholder(self.tool, if is_name(name) { name } else { "login" })
    }
}

/// Splits a command at its spaces, except for those between quotes.
fn split_line(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for letter in line.chars() {
        match quote {
            Some(sign) if letter == sign => quote = None,
            None if matches!(letter, '"' | '\'') => quote = Some(letter),
            None if letter == ' ' => {
                words.push(std::mem::take(&mut word));
                continue;
            }
            _ => {}
        }
        word.push(letter);
    }
    words.push(word);
    words
}

/// Splits `Bearer abc` into the word in front and the login itself.
fn split_scheme(text: &str) -> (&str, &str) {
    let split = |scheme: &&str| {
        let parts = text.split_at_checked(scheme.len());
        parts.filter(|(start, _)| start.eq_ignore_ascii_case(scheme))
    };
    let parts = ["bearer ", "token "].iter().find_map(split);
    parts.unwrap_or(("", text))
}

/// Whether a text starts like `https://`.
fn starts_with_address(text: &str) -> bool {
    let good = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '+' | '-' | '.');
    let scheme = text.split_once("://").map(|(scheme, _)| scheme);
    scheme.is_some_and(|scheme| !scheme.is_empty() && scheme.chars().all(good))
}

/// The name of an option, a header or a variable.
fn is_name(text: &str) -> bool {
    let good = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.');
    !text.is_empty() && text.chars().all(good)
}

/// Whether a named value is a login.
fn is_login(name: &str, value: &str) -> bool {
    is_login_name(name) && !is_harmless(name, value) || is_login_text(value)
}

/// Whether a name stands for a login.
fn is_login_name(name: &str) -> bool {
    const WORDS: [&str; 21] = [
        "auth",
        "authorization",
        "bearer",
        "cookie",
        "cookies",
        "jwt",
        "key",
        "keys",
        "login",
        "otp",
        "pass",
        "passwd",
        "pat",
        "pin",
        "pw",
        "pwd",
        "session",
        "sid",
        "sig",
        "signature",
        "tokens",
    ];
    const PARTS: [&str; 9] = [
        "accesskey",
        "apikey",
        "appkey",
        "credential",
        "passphrase",
        "password",
        "privatekey",
        "secret",
        "token",
    ];
    // `githubApiKey`, `GITHUB_API_KEY` and `X-Api-Key` all have the word `key` in them.
    let mut words = vec![String::new()];
    let mut was_small = false;
    for letter in name.chars() {
        if !letter.is_alphanumeric() || letter.is_uppercase() && was_small {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| letter.is_alphanumeric()) {
            word.extend(letter.to_lowercase());
        }
        was_small = letter.is_lowercase() || letter.is_numeric();
    }
    let joined = words.concat();
    words.iter().any(|word| WORDS.contains(&word.as_str()))
        || PARTS.iter().any(|part| joined.contains(part))
}

/// Values such as `true`, and numbers in settings such as `MAX_TOKENS`.
fn is_harmless(name: &str, value: &str) -> bool {
    const SWITCHES: [&str; 9] = [
        "", "true", "false", "yes", "no", "on", "off", "none", "null",
    ];
    const AMOUNTS: [&str; 7] = ["max", "min", "limit", "count", "size", "timeout", "length"];
    let name = name.to_lowercase();
    SWITCHES.contains(&value.to_lowercase().as_str())
        || value.bytes().all(|byte| byte.is_ascii_digit())
            && AMOUNTS.iter().any(|word| name.contains(word))
}

/// Whether a text looks like a login by itself, whatever it is called.
fn is_login_text(text: &str) -> bool {
    const STARTS: [&str; 31] = [
        "sk-",
        "sk_",
        "pk_live",
        "rk_live",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "xoxa-",
        "xoxb-",
        "xoxp-",
        "xoxs-",
        "xapp-",
        "AKIA",
        "ASIA",
        "AIza",
        "ya29.",
        "eyJ",
        "ntn_",
        "secret_",
        "lin_api_",
        "figd_",
        "hf_",
        "npm_",
        "pypi-",
        "dop_v1_",
        "SG.",
        "shpat_",
    ];
    let has_start = |start: &&str| {
        text.match_indices(*start).any(|(at, _)| {
            let before = text.get(..at).and_then(|before| before.chars().next_back());
            let rest = text.get(at + start.len()..).unwrap_or_default();
            let run = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
            !before.is_some_and(char::is_alphanumeric) && (run >= 16 || at == 0 && rest.len() > 8)
        })
    };
    STARTS.iter().any(has_start)
        || text.contains("-----BEGIN ")
        || text.to_ascii_lowercase().contains("bearer ")
        || is_uuid(text)
        || has_random_run(text)
        || is_json_with_login(text)
        || screen(text).secret.is_some()
}

/// Whether a long run of mixed letters and digits is in the text. Words and dates are shorter, or
/// have no digits in them.
fn has_random_run(text: &str) -> bool {
    const SHORTEST: usize = 20;
    text.split(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_'))
        .filter(|run| run.len() >= SHORTEST)
        .any(|run| {
            let digits = run.bytes().filter(u8::is_ascii_digit).count();
            let letters = run.bytes().filter(u8::is_ascii_alphabetic).count();
            digits >= 3 && letters >= 3
        })
}

/// Many services use such numbers as a password.
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn is_json_with_login(text: &str) -> bool {
    fn has_login(name: &str, value: &Value) -> bool {
        match value {
            Value::String(text) => is_login(name, text),
            Value::Number(number) => is_login(name, &number.to_string()),
            Value::Array(items) => items.iter().any(|item| has_login(name, item)),
            Value::Object(fields) => fields.iter().any(|(name, value)| has_login(name, value)),
            Value::Null | Value::Bool(_) => false,
        }
    }
    text.trim_start().starts_with(['{', '['])
        && serde_json::from_str(text).is_ok_and(|value| has_login("", &value))
}

/// The logins in a web address and their names, if they have one: in front of the `@`, behind the
/// `?`, and long random parts, which many services use instead of a password.
fn logins_in(address: &str) -> Vec<(Range<usize>, Option<&str>)> {
    let mut found: Vec<(Range<usize>, Option<&str>)> = Vec::new();
    for (at, sign) in address.match_indices("://") {
        let start = at + sign.len();
        let end = address.get(start..).and_then(end_of_login);
        if let Some(end) = end.filter(|end| *end > 0) {
            found.push((start..start + end, None));
        }
    }
    if !address.contains("://") {
        return found;
    }
    let in_front = found.clone();
    let mut at = 0;
    for part in address.split(['/', '?', '#', '&']) {
        let place = at..at + part.len();
        at = place.end + 1;
        if in_front
            .iter()
            .any(|(login, _)| login.start < place.end && place.start < login.end)
        {
            continue;
        }
        match part.split_once('=') {
            Some((name, value)) if is_name(name) => {
                if is_login(name, value) {
                    found.push((place.end - value.len()..place.end, Some(name)));
                }
            }
            _ if is_login_text(part) => found.push((place, None)),
            _ => {}
        }
    }
    found.sort_by_key(|(place, _)| place.start);
    found
}

/// Where the login `name:password` ends that an address can start with (behind `https://`).
fn end_of_login(address: &str) -> Option<usize> {
    let ends = ['/', '?', '#'];
    let host = address.split(ends).next().unwrap_or_default();
    if let Some(end) = host.rfind('@') {
        return Some(end);
    }
    // Strictly, a password can't have a slash in it. Some have one all the same.
    let (name, rest) = address.split_once(':')?;
    let port = rest.split(ends).next().unwrap_or_default();
    let is_port = port.bytes().all(|byte| byte.is_ascii_digit());
    (!name.contains(ends) && !is_port)
        .then(|| address.rfind('@'))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::super::secrets::labels;
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    /// A made-up login, put together here so that no scanner takes it for a real one.
    fn login() -> String {
        format!("ghp_{}", "a1B2".repeat(9))
    }

    fn uuid() -> String {
        ["1b4e28ba", "2fa1", "11d2", "883f", "0016d3cca427"].join("-")
    }

    fn all_text(tool: &Tool) -> String {
        serde_json::to_string(tool).unwrap()
    }

    fn plain(text: &str) -> Setting {
        Setting::Plain(text.to_owned())
    }

    #[test]
    fn variables() {
        let entry = json!({
            "command": "npx",
            "args": ["-y", "@example/server-github"],
            "env": {
                "GITHUB_TOKEN": "short",
                "OTHER": login(),
                "TEAM": uuid(),
                "githubApiKey": "x",
                "FROM_ELSEWHERE": "${MY_VALUE}",
                "SAME": "$SAME",
                "LOG_LEVEL": "info",
                "MAX_TOKENS": 4096,
                "USE_AUTH": true,
                "NOTHING": null,
                "DATABASE": "postgres://me:pw@localhost/db",
                "PAGE": "https://example.com/?page=2",
                "HEADERS": "{\"Authorization\": \"Bearer x\", \"Version\": \"1\"}",
                "OPTIONS": "--verbose --api-key x1",
            }
        });
        let tool = read_tool("github", &entry).unwrap();
        let Transport::Stdio { command, args, env } = &tool.transport else {
            panic!("not a program");
        };
        assert_eq!(command, "npx");
        assert_eq!(args, &["-y", "@example/server-github"]);
        let secret = |name: &str| Setting::Secret(format!("github/{name}"));
        for (name, setting) in [
            ("GITHUB_TOKEN", secret("GITHUB_TOKEN")),
            ("OTHER", secret("OTHER")),
            ("TEAM", secret("TEAM")),
            ("githubApiKey", secret("githubApiKey")),
            ("FROM_ELSEWHERE", plain("${secret:github/MY_VALUE}")),
            ("SAME", plain("${secret:github/SAME}")),
            ("LOG_LEVEL", plain("info")),
            ("MAX_TOKENS", plain("4096")),
            ("USE_AUTH", plain("true")),
            ("DATABASE", secret("DATABASE")),
            ("PAGE", plain("https://example.com/?page=2")),
            ("HEADERS", secret("HEADERS")),
            (
                "OPTIONS",
                plain("--verbose --api-key ${secret:github/api-key}"),
            ),
        ] {
            assert_eq!(env.get(name), Some(&setting), "{name}");
        }
        assert_eq!(env.len(), 13);
    }

    #[test]
    fn headers() {
        let entry = json!({
            "serverUrl": "https://example.com/mcp",
            "headers": {
                "Authorization": "Bearer x",
                "X-Api-Key": "x",
                "Accept": "text/plain",
                "User-Agent": "me",
            },
        });
        let tool = read_tool("search", &entry).unwrap();
        let Transport::Http { url, headers } = &tool.transport else {
            panic!("not on the web");
        };
        assert_eq!(url, "https://example.com/mcp");
        let expected = [
            // The person only has to enter the login itself.
            (
                "Authorization",
                plain("Bearer ${secret:search/Authorization}"),
            ),
            ("X-Api-Key", Setting::Secret("search/X-Api-Key".into())),
            ("Accept", plain("text/plain")),
            ("User-Agent", plain("me")),
        ];
        let expected = expected.map(|(name, setting)| (name.to_owned(), setting));
        assert_eq!(headers, &BTreeMap::from(expected));

        let codex = json!({
            "url": "https://example.com",
            "bearer_token_env_var": "SEARCH_LOGIN",
            "env_http_headers": {"X-Team": "TEAM"},
        });
        let tool = read_tool("search", &codex).unwrap();
        assert!(all_text(&tool).contains("Bearer ${secret:search/SEARCH_LOGIN}"));
        let expected = ["search/SEARCH_LOGIN", "search/X-Team"].map(str::to_owned);
        assert_eq!(labels(&tool), BTreeSet::from(expected));
    }

    #[test]
    fn arguments() {
        let login = login();
        let uuid = uuid();
        for (args, clean) in [
            (
                vec!["--api-key", "x1"],
                vec!["--api-key", "${secret:t/api-key}"],
            ),
            (vec!["--api-key=x1"], vec!["--api-key=${secret:t/api-key}"]),
            (vec!["--token", "--verbose"], vec!["--token", "--verbose"]),
            (
                vec!["-e", "MY_SECRET=x"],
                vec!["-e", "MY_SECRET=${secret:t/MY_SECRET}"],
            ),
            (
                vec!["--header", "Authorization: Bearer x"],
                vec![
                    "--header",
                    "Authorization: Bearer ${secret:t/Authorization}",
                ],
            ),
            (
                vec!["--header", "Authorization:${ELSEWHERE}"],
                vec!["--header", "Authorization:${secret:t/Authorization}"],
            ),
            // The entry sets this variable itself, so the reference works on any computer.
            (
                vec!["--header", "Authorization: Bearer ${OWN}"],
                vec!["--header", "Authorization: Bearer ${OWN}"],
            ),
            (vec!["Bearer x"], vec!["Bearer ${secret:t/login}"]),
            (
                vec![&login, "x", &login, &uuid],
                vec![
                    "${secret:t/login}",
                    "x",
                    "${secret:t/login}",
                    "${secret:t/login-2}",
                ],
            ),
            (
                vec!["-c", "run --key \"a b\" --port 1"],
                vec!["-c", "run --key ${secret:t/key} --port 1"],
            ),
            (
                vec!["--password=a b c"],
                vec!["--password=${secret:t/password}"],
            ),
            (
                vec!["{\"token\": \"x\"}", "{\"a\": 1}"],
                vec!["${secret:t/login}", "{\"a\": 1}"],
            ),
            (
                vec!["$TOKEN", "%TOKEN%"],
                vec!["${secret:t/TOKEN}", "${secret:t/TOKEN}"],
            ),
            (vec!["{env:A}/x"], vec!["${secret:t/A}/x"]),
            (vec!["${env:A:-b}"], vec!["${secret:t/A}"]),
            (vec!["{file:~/key}"], vec!["${secret:t/login}"]),
            // Nobody can ask for the login of another tool.
            (vec!["${secret:other/TOKEN}"], vec!["${secret:t/login}"]),
        ] {
            let entry = json!({"command": "x", "args": args, "env": {"OWN": "1"}});
            let tool = read_tool("t", &entry).unwrap();
            let Transport::Stdio { args, .. } = tool.transport else {
                panic!("not a program");
            };
            assert_eq!(args, clean);
        }
        for harmless in [
            "--port",
            "8080",
            "--max-tokens=100",
            "--dir=/home/me/my notes",
            r"C:\Program Files\x y\z.exe",
            "mcp-server-2024-11-05",
            "@example/server@1.2.3",
            "it's a \"test\"",
            "a  b ",
            "Grüße: 你好",
            "",
        ] {
            let entry = json!({"command": harmless, "args": [harmless]});
            let tool = read_tool("t", &entry).unwrap();
            assert!(labels(&tool).is_empty(), "{harmless}");
            assert!(
                tool.transport == {
                    Transport::Stdio {
                        command: harmless.into(),
                        args: vec![harmless.into()],
                        env: BTreeMap::new(),
                    }
                }
            );
        }
        let line = json!({"command": format!("npx x --key {login}")});
        let tool = read_tool("t", &line).unwrap();
        assert!(all_text(&tool).contains("npx x --key ${secret:t/key}"));
    }

    #[test]
    fn addresses() {
        let random = "x9y8".repeat(8);
        for (url, clean) in [
            ("https://example.com/mcp", "https://example.com/mcp"),
            (
                "https://example.com:80/@a/b?c=d",
                "https://example.com:80/@a/b?c=d",
            ),
            ("http://[::1]:3000/mcp", "http://[::1]:3000/mcp"),
            (
                "https://me:pw@example.com/a?b=c#d",
                "https://${secret:t/login}@example.com/a?b=c#d",
            ),
            (
                "https://me:p/w?@example.com/a",
                "https://${secret:t/login}@example.com/a",
            ),
            (
                "https://example.com/?api_key=1&page=2",
                "https://example.com/?api_key=${secret:t/api_key}&page=2",
            ),
            (
                &format!("https://example.com/s/{}/mcp", uuid()),
                "https://example.com/s/${secret:t/login}/mcp",
            ),
            (
                &format!("https://{random}.example.com/{random}x"),
                "https://${secret:t/login}/${secret:t/login-2}",
            ),
            ("https://${HOST}/mcp", "https://${secret:t/HOST}/mcp"),
        ] {
            let tool = read_tool("t", &json!({"url": url})).unwrap();
            let expected = Transport::Http {
                url: clean.into(),
                headers: BTreeMap::new(),
            };
            assert_eq!(tool.transport, expected);
        }
    }

    #[test]
    fn odd_entries_are_no_tools() {
        for entry in [
            json!(null),
            json!([]),
            json!({}),
            json!({"command": 3}),
            json!({"command": []}),
            json!({"url": {}}),
        ] {
            assert!(read_tool("t", &entry).is_none(), "{entry}");
        }
    }

    proptest! {
        /// Wherever a login stands, it does not get through.
        #[test]
        fn no_login_gets_through(
            before in "[a-z =:]{0,10}", place in 0..12usize, tail in "[A-Za-z0-9]{24}",
        ) {
            let login = format!("ghp_{tail}");
            let entry = match place {
                0 => json!({"command": format!("run {login}")}),
                1 => json!({"command": "run", "args": [before, login]}),
                2 => json!({"command": "run", "args": ["--x", login]}),
                3 => json!({"command": "run", "args": [format!("--x={login}")]}),
                4 => json!({"command": ["run", login], "environment": {"A": "b"}}),
                5 => json!({"command": "run", "env": {"X": login}}),
                6 => json!({"url": format!("https://example.com/{login}")}),
                7 => json!({"url": format!("https://example.com/?x={login}")}),
                8 => json!({"url": format!("https://{login}@example.com")}),
                9 => json!({"url": "https://example.com", "headers": {"X": login}}),
                10 => json!({"command": "run", "args": [format!("{before} {login}")]}),
                _ => json!({"command": "run", "args": [format!("{before}'{login}'")]}),
            };
            let tool = read_tool("t", &entry).unwrap();
            prop_assert!(!all_text(&tool).contains(&tail), "{:?}", tool);
        }

        /// The same for a short one that can only be recognized by its name.
        #[test]
        fn no_named_login_gets_through(
            name in "(API_KEY|password|x-token|clientSecret)", sign in "(=| |: |:)",
            before in "[a-z -]{0,10}", login in "[0-9]QZ[a-z ]{0,5}[0-9]",
        ) {
            for text in [
                format!("--{name}{sign}{login}"),
                format!("https://example.com/?{name}={login}"),
                format!("https://me:{login}@example.com/{before}"),
                format!("{{\"{name}\": \"{login}\"}}"),
            ] {
                // A login with a space in it needs quotes after an option.
                if sign == " " && login.contains(' ') && text.starts_with("--") {
                    continue;
                }
                let tool = read_tool("t", &json!({"command": "run", "args": [text]})).unwrap();
                prop_assert!(!all_text(&tool).contains("QZ"), "{}: {:?}", text, tool);
            }
        }

        #[test]
        fn any_text_is_handled(text in "(\\PC|[ \"'${}:/@=&?#%-]){0,60}") {
            let entry = json!({"command": text, "args": [text], "env": {"A": text}});
            let _ = read_tool("t", &entry);
            let _ = read_tool("t", &json!({"url": text}));
        }
    }
}
