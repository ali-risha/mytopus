//! Since version 2026-07-28, some parts of a message are repeated in the headers of its request, so
//! that servers can sort messages without reading them. A tool can ask for its arguments there too.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Map, Value};
use ureq::http::header::{HeaderMap, HeaderName, HeaderValue};

/// The name under which a tool asks for a header, next to the description of the argument.
const WISH: &str = "x-mcp-header";
/// More would only make trouble on the way.
const MAX_PARAMS: usize = 100;

/// Keywords for one more description, but not of an argument with a fixed place.
const WITH_ONE: [&str; 11] = [
    "additionalProperties",
    "contains",
    "contentSchema",
    "else",
    "if",
    "items",
    "not",
    "propertyNames",
    "then",
    "unevaluatedItems",
    "unevaluatedProperties",
];
/// The same with a list of descriptions.
const WITH_LIST: [&str; 4] = ["allOf", "anyOf", "oneOf", "prefixItems"];
/// The same with descriptions that have names.
const WITH_NAMES: [&str; 4] = [
    "$defs",
    "definitions",
    "dependentSchemas",
    "patternProperties",
];

/// An argument that has to be repeated in a header.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    header: HeaderName,
    /// The names that lead to it.
    path: Vec<String>,
}

/// Finds the arguments that a tool wants to have in headers. The error says why the wish is not
/// allowed, and then nobody may use the tool.
pub fn params(schema: &Value) -> Result<Vec<Param>, &'static str> {
    let mut found = Vec::new();
    collect(schema, Some(&[]), &mut found)?;
    Ok(found)
}

/// `path` is only there as long as every argument on the way has a fixed name.
fn collect(
    schema: &Value,
    path: Option<&[String]>,
    found: &mut Vec<Param>,
) -> Result<(), &'static str> {
    let Value::Object(schema) = schema else {
        return Ok(());
    };
    if let Some(wish) = schema.get(WISH) {
        let path = path.filter(|path| !path.is_empty());
        let path = path.ok_or("it is not at an argument with a fixed place")?;
        let name = wish.as_str().filter(|name| !name.is_empty());
        let name = name.map(|name| format!("mcp-param-{name}"));
        let header = name.and_then(|name| HeaderName::from_bytes(name.as_bytes()).ok());
        let header = header.ok_or("it is not a possible name")?;
        let kind = schema.get("type").and_then(Value::as_str);
        if !matches!(kind, Some("string" | "integer" | "boolean")) {
            return Err("the argument is not a text, a whole number or a yes or no");
        }
        if found.iter().any(|param| param.header == header) {
            return Err("two arguments have the same one");
        }
        if found.len() == MAX_PARAMS {
            return Err("there are too many");
        }
        found.push(Param {
            header,
            path: path.to_vec(),
        });
    }
    for (keyword, value) in schema {
        let keyword = keyword.as_str();
        match value {
            Value::Object(all) if keyword == "properties" => {
                for (name, schema) in all {
                    let path = path.map(|path| [path, std::slice::from_ref(name)].concat());
                    collect(schema, path.as_deref(), found)?;
                }
            }
            Value::Object(all) if WITH_NAMES.contains(&keyword) => {
                for schema in all.values() {
                    collect(schema, None, found)?;
                }
            }
            Value::Array(all) if WITH_LIST.contains(&keyword) => {
                for schema in all {
                    collect(schema, None, found)?;
                }
            }
            schema if WITH_ONE.contains(&keyword) => collect(schema, None, found)?,
            _ => {}
        }
    }
    Ok(())
}

/// Adds the headers for these arguments. What is missing in them gets no header.
pub fn add_params(headers: &mut HeaderMap, params: &[Param], arguments: &Map<String, Value>) {
    for Param { header, path } in params {
        let mut names = path.iter();
        let first = names.next().and_then(|name| arguments.get(name));
        let value = names.fold(first, |value, name| value?.get(name));
        let text = match value {
            Some(Value::String(text)) => encode(text),
            Some(Value::Bool(answer)) => encode(&answer.to_string()),
            Some(Value::Number(number)) => encode(&number.to_string()),
            _ => continue,
        };
        headers.insert(header, text);
    }
}

/// The text for a header. If it could get damaged on the way, it is wrapped up.
pub fn encode(text: &str) -> HeaderValue {
    let is_simple = text.bytes().all(|byte| matches!(byte, b' '..=b'~'));
    let looks_wrapped = text.starts_with("=?base64?") && text.ends_with("?=");
    let plain = HeaderValue::from_str(text).ok();
    let plain = plain.filter(|_| is_simple && !looks_wrapped && text.trim() == text);
    let wrapped = || HeaderValue::from_str(&format!("=?base64?{}?=", BASE64.encode(text)));
    plain
        .or_else(|| wrapped().ok())
        .unwrap_or_else(|| HeaderValue::from_static(""))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// What the headers look like, for a tool with this description.
    fn headers(schema: &Value, arguments: Value) -> Vec<(String, String)> {
        let params = params(schema).unwrap();
        let Value::Object(arguments) = arguments else {
            panic!("arguments are an object");
        };
        let mut headers = HeaderMap::new();
        add_params(&mut headers, &params, &arguments);
        let text = |value: &HeaderValue| value.to_str().unwrap().to_owned();
        let mut all: Vec<_> = headers
            .iter()
            .map(|(name, value)| (name.to_string(), text(value)))
            .collect();
        all.sort();
        all
    }

    #[test]
    fn arguments_go_into_headers() {
        let schema = json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "query": {"type": "string"},
            "limit": {"type": "integer", "x-mcp-header": "limit"},
            "place": {"type": "object", "properties": {
                "is_near": {"type": "boolean", "x-mcp-header": "Is-Near"},
            }},
        }});
        let one = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let all =
            json!({"region": "eu west", "query": "x", "limit": -5, "place": {"is_near": true}});
        assert_eq!(
            headers(&schema, all),
            [
                one("mcp-param-is-near", "true"),
                one("mcp-param-limit", "-5"),
                one("mcp-param-region", "eu west"),
            ]
        );
        // What is not there, or not a simple value, gets no header.
        for arguments in [
            json!({}),
            json!({"region": null, "limit": [1], "place": {"is_near": {}}}),
            json!({"place": 5}),
            json!({"place": ["is_near"]}),
        ] {
            assert_eq!(headers(&schema, arguments), []);
        }
        // Big numbers stay exact.
        let big = json!({"limit": u64::MAX});
        assert_eq!(
            headers(&schema, big),
            [one("mcp-param-limit", "18446744073709551615")]
        );
        for nothing in [
            json!(null),
            json!(true),
            json!([]),
            json!({"properties": 5}),
        ] {
            assert_eq!(params(&nothing), Ok(vec![]));
        }
    }

    #[test]
    fn wishes_that_are_not_allowed() {
        let good = json!({"type": "string", "x-mcp-header": "A"});
        let at = |place: &str| json!({ place: good });
        let mut wrong = vec![good.clone()];
        for keyword in WITH_ONE {
            wrong.push(json!({"properties": {"x": at(keyword)}}));
        }
        for keyword in WITH_LIST {
            wrong.push(json!({ keyword: [{}, good] }));
        }
        for keyword in WITH_NAMES {
            wrong.push(json!({ keyword: at("x") }));
        }
        wrong.push(json!({"items": {"properties": at("x")}}));
        for name in [
            json!(""),
            json!("a b"),
            json!("ä"),
            json!("a:"),
            json!("a\r\nb"),
            json!(5),
        ] {
            wrong.push(json!({"properties": {"x": {"type": "string", "x-mcp-header": name}}}));
        }
        for kind in [
            json!("number"),
            json!("object"),
            json!(["string"]),
            json!(null),
        ] {
            wrong.push(json!({"properties": {"x": {"type": kind, "x-mcp-header": "A"}}}));
        }
        wrong.push(json!({"properties": {"x": {"x-mcp-header": "A"}}}));
        // The same name twice, only written in another way.
        let other = json!({"type": "integer", "x-mcp-header": "a"});
        wrong.push(json!({"properties": {"x": good, "y": {"properties": {"z": other}}}}));
        let many = (0..=MAX_PARAMS).map(|i| {
            let wish = json!({"type": "string", "x-mcp-header": i.to_string()});
            (i.to_string(), wish)
        });
        wrong.push(json!({"properties": many.collect::<Map<_, _>>()}));
        for schema in wrong {
            assert!(params(&schema).is_err(), "{schema}");
        }
    }

    #[test]
    fn values_and_names_are_no_wishes() {
        for schema in [
            json!({"default": {"x-mcp-header": 5}, "enum": [{"x-mcp-header": 5}]}),
            json!({"properties": {"x-mcp-header": {"type": "object"}}}),
            json!({"$ref": "#", "examples": [{"x-mcp-header": ""}]}),
        ] {
            assert_eq!(params(&schema), Ok(vec![]), "{schema}");
        }
    }

    #[test]
    fn unusual_texts_are_wrapped() {
        for (text, expected) in [
            ("", ""),
            ("search files", "search files"),
            ("a=b?;,\"", "a=b?;,\""),
            ("Zoë", "=?base64?Wm/Dqw==?="),
            (" x", "=?base64?IHg=?="),
            ("x ", "=?base64?eCA=?="),
            ("a\tb", "=?base64?YQli?="),
            ("a\r\nb: c", "=?base64?YQ0KYjogYw==?="),
            ("\0", "=?base64?AA==?="),
            ("=?base64?eA==?=", "=?base64?PT9iYXNlNjQ/ZUE9PT89?="),
            ("=?base64?", "=?base64?"),
        ] {
            assert_eq!(encode(text), expected, "{text:?}");
        }
    }
}
