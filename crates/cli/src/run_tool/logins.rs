//! Keeps the logins of a tool out of what the agent reads.
//!
//! Some servers repeat a login in their answer, so that people find their mistake. But what the
//! agent gets is in its chat, and from there it goes to the company that runs its model.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;

use crate::mcp::folder::decode;

/// This stands in the place of a login.
const HIDDEN: &str = "[login hidden by Mytopus]";
/// Anything shorter could be a part of normal words.
const SHORTEST: usize = 8;

/// The logins in every form in which the server could repeat them. The longest ones come first,
/// because one can be a part of another.
pub struct Logins(Vec<String>);

/// As in a web address, where most signs are written as codes.
fn encode(text: &str) -> String {
    let code = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(code).collect()
}

fn forms(login: &str) -> Vec<String> {
    let mut all = vec![login.to_owned()];
    all.extend(decode(login));
    // This is a name and a password. The server knows how to read it.
    let basic = login.split_once(' ');
    let basic = basic.filter(|(kind, _)| kind.eq_ignore_ascii_case("basic"));
    let basic = basic.and_then(|(_, text)| BASE64.decode(text.trim()).ok());
    all.extend(basic.and_then(|text| String::from_utf8(text).ok()));
    for text in all.clone() {
        if text.contains(':') {
            all.push(BASE64.encode(&text));
        }
        // `Bearer …`, `name:password` and `key=…`: what comes first is not the secret.
        let parts = [' ', ':', '='].into_iter();
        let parts = parts.filter_map(|sign| Some(text.split_once(sign)?.1.trim().to_owned()));
        all.extend(parts);
    }
    let codes: Vec<String> = all.iter().map(|text| encode(text)).collect();
    all.extend(codes);
    all
}

impl Logins {
    pub fn new<'a>(logins: impl IntoIterator<Item = &'a str>) -> Self {
        let all = logins.into_iter().flat_map(|login| forms(login.trim()));
        let all: BTreeSet<String> = all
            .filter(|text| text.chars().count() >= SHORTEST)
            .collect();
        let mut all: Vec<String> = all.into_iter().collect();
        all.sort_by_key(|text| Reverse(text.len()));
        Self(all)
    }

    /// Takes them out of a message. Says whether there was one.
    pub fn hide(&self, message: &mut Value) -> bool {
        match message {
            Value::String(text) => self.hide_in(text),
            Value::Array(all) => all
                .iter_mut()
                .fold(false, |found, value| self.hide(value) | found),
            Value::Object(fields) => {
                let is_in = |name: &String| self.0.iter().any(|login| name.contains(login));
                let mut found = fields.keys().any(is_in);
                if found {
                    let renamed = std::mem::take(fields).into_iter().map(|(mut name, value)| {
                        self.hide_in(&mut name);
                        (name, value)
                    });
                    *fields = renamed.collect();
                }
                for value in fields.values_mut() {
                    found |= self.hide(value);
                }
                found
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => false,
        }
    }

    fn hide_in(&self, text: &mut String) -> bool {
        let mut found = false;
        for login in &self.0 {
            if text.contains(login) {
                *text = text.replace(login, HIDDEN);
                found = true;
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Invented, and put together here so that no scanner mistakes it for a real one.
    fn secret() -> String {
        "s3".repeat(8)
    }

    #[test]
    fn a_login_is_hidden_in_all_its_forms() {
        let secret = secret();
        let odd = "pä/ss wörd=1";
        let coded = "p%C3%A4%2Fss%20w%C3%B6rd%3D1";
        let base64 = BASE64.encode(format!("me:{odd}"));
        for (login, repeated) in [
            (format!("Bearer {secret}"), format!("Bearer {secret}")),
            (format!("Bearer {secret}"), secret.clone()),
            (format!(" {secret}\r\n"), secret.clone()),
            (format!("me:{secret}"), secret.clone()),
            (format!("session={secret}"), secret.clone()),
            // From an address, and what the server makes of it.
            (format!("me:{coded}"), format!("me:{coded}")),
            (format!("me:{coded}"), odd.to_owned()),
            (format!("me:{coded}"), format!("Basic {base64}")),
            (format!("me:{odd}"), coded.to_owned()),
            (format!("Basic {base64}"), base64.clone()),
            (format!("basic {base64}"), format!("me:{odd}")),
            (format!("Basic {base64}"), odd.to_owned()),
        ] {
            let logins = Logins::new([login.as_str()]);
            let mut text = json!(format!("“{repeated}” is not valid."));
            assert!(logins.hide(&mut text), "{login:?}: {repeated:?}");
            let text = text.as_str().unwrap();
            assert!(
                text.ends_with(&format!("{HIDDEN}” is not valid.")),
                "{text}"
            );
            for part in [&secret, odd, coded, &base64] {
                assert!(!text.contains(part), "{login:?}: {text}");
            }
        }
    }

    #[test]
    fn it_can_be_anywhere_in_a_message() {
        let secret = secret();
        let logins = Logins::new([secret.as_str(), "", "short"]);
        let mut message = json!({
            "id": 1,
            "list": [null, true, 1.5, [format!("a {secret} b {secret}")]],
            secret.clone(): {"deep": {"er": secret}},
            "short": "This is a short text.",
        });
        assert!(logins.hide(&mut message));
        let expected = json!({
            "id": 1,
            "list": [null, true, 1.5, [format!("a {HIDDEN} b {HIDDEN}")]],
            HIDDEN: {"deep": {"er": HIDDEN}},
            "short": "This is a short text.",
        });
        assert_eq!(message, expected);
        assert!(!logins.hide(&mut message));
        assert!(!Logins::new([]).hide(&mut json!("anything")));
    }
}
