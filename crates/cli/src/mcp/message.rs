//! Messages of JSON-RPC 2.0, the language under MCP.

use serde_json::{Map, Value, json};

/// The text is not JSON.
pub const BROKEN: i64 = -32700;
/// It is JSON, but not a message.
pub const NOT_A_MESSAGE: i64 = -32600;
pub const UNKNOWN_METHOD: i64 = -32601;
pub const WRONG_PARAMS: i64 = -32602;
pub const INTERNAL: i64 = -32603;

/// How much memory a message may need. Short values such as `0,0,0` need many times their length.
pub const MAX_WEIGHT: usize = 64 << 20;
/// About what one value needs, together with its name.
const WEIGHT_OF_VALUE: usize = size_of::<Value>() + size_of::<String>() + 16;

pub enum Message {
    Request(Request),
    /// Nobody waits for an answer to it.
    Notification {
        method: String,
        params: Map<String, Value>,
    },
    /// An answer to an earlier request.
    Answer {
        id: Value,
        /// The error is an object with a code and a message, if the other side is correct.
        result: Result<Value, Value>,
    },
    /// Not a message at all. If there is an id, the other side can know what this is about.
    Wrong {
        id: Option<Value>,
        why: Refusal,
    },
}

pub struct Request {
    /// A text or a whole number.
    pub id: Value,
    pub method: String,
    pub params: Map<String, Value>,
}

/// Why a request gets no result.
#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl Refusal {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The error object for an answer.
    pub fn to_error(&self) -> Value {
        let mut error = json!({"code": self.code, "message": self.message});
        if let Some(data) = &self.data {
            error["data"] = data.clone();
        }
        error
    }
}

/// About how much memory this text needs once it is taken apart.
pub fn weight(text: &[u8]) -> usize {
    let (mut values, mut in_text, mut is_escaped) = (1_usize, false, false);
    for byte in text {
        match byte {
            _ if is_escaped => is_escaped = false,
            b'\\' => is_escaped = in_text,
            b'"' => in_text = !in_text,
            b',' | b'[' | b'{' if !in_text => values += 1,
            _ => {}
        }
    }
    text.len()
        .saturating_add(values.saturating_mul(WEIGHT_OF_VALUE))
}

/// Takes one line apart. It can still be anything that JSON allows.
pub fn parse(text: &[u8]) -> Result<Value, Refusal> {
    if weight(text) > MAX_WEIGHT {
        return Err(Refusal::new(NOT_A_MESSAGE, "This message is too big."));
    }
    // Where exactly it is broken helps nobody, and the text itself can be private.
    serde_json::from_slice(text).map_err(|_| Refusal::new(BROKEN, "This is not valid JSON."))
}

fn is_id(value: &Value) -> bool {
    match value {
        Value::String(_) => true,
        Value::Number(number) => number.is_i64() || number.is_u64(),
        _ => false,
    }
}

impl Message {
    pub fn read(value: Value) -> Self {
        let wrong = |id, code, why: &str| Self::Wrong {
            id,
            why: Refusal::new(code, why),
        };
        let Value::Object(mut message) = value else {
            return wrong(None, NOT_A_MESSAGE, "A message has to be a JSON object.");
        };
        let id = message.remove("id");
        // An answer never gets an answer, no matter what is wrong with it. Otherwise two programs
        // could send errors to each other for ever.
        if !message.contains_key("method")
            && (message.contains_key("result") || message.contains_key("error"))
        {
            return Self::Answer {
                id: id.unwrap_or_default(),
                result: match message.remove("error") {
                    Some(error) => Err(error),
                    None => Ok(message.remove("result").unwrap_or_default()),
                },
            };
        }
        if id.as_ref().is_some_and(|id| !is_id(id)) {
            let why = "An id has to be a text or a whole number.";
            return wrong(None, NOT_A_MESSAGE, why);
        }
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return wrong(id, NOT_A_MESSAGE, "A message needs \"jsonrpc\": \"2.0\".");
        }
        let Some(Value::String(method)) = message.remove("method") else {
            return wrong(id, NOT_A_MESSAGE, "A message needs the name of a method.");
        };
        let params = match message.remove("params") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(params)) => params,
            Some(_) => return wrong(id, WRONG_PARAMS, "The params have to be a JSON object."),
        };
        match id {
            Some(id) => Self::Request(Request { id, method, params }),
            None => Self::Notification { method, params },
        }
    }
}

pub fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// The id is `null` if nobody knows which request this is about.
pub fn error(id: Option<&Value>, refusal: &Refusal) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": refusal.to_error()})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Message {
        Message::read(parse(text.as_bytes()).unwrap())
    }

    #[test]
    fn the_three_kinds_of_messages() {
        let Message::Request(request) =
            read(r#"{"jsonrpc":"2.0","id":"a","method":"m","params":{"x":1}}"#)
        else {
            panic!("not a request");
        };
        assert_eq!(request.id, "a");
        assert_eq!(request.method, "m");
        assert_eq!(Value::Object(request.params), json!({"x": 1}));

        for params in ["", r#","params":null"#, r#","params":{}"#] {
            let text = format!(r#"{{"jsonrpc":"2.0","method":"m"{params}}}"#);
            let Message::Notification { method, params } = read(&text) else {
                panic!("not a notification: {text}");
            };
            assert!(method == "m" && params.is_empty());
        }

        let Message::Answer { id, result } = read(r#"{"jsonrpc":"2.0","id":7,"result":[]}"#) else {
            panic!("not an answer");
        };
        assert_eq!((id, result), (json!(7), Ok(json!([]))));
    }

    #[test]
    fn what_is_wrong_is_said_with_the_id() {
        for (text, id, code) in [
            ("5", None, NOT_A_MESSAGE),
            ("{}", None, NOT_A_MESSAGE),
            (r#"{"id":1,"method":"m"}"#, Some(json!(1)), NOT_A_MESSAGE),
            (
                r#"{"jsonrpc":"1.0","id":1,"method":"m"}"#,
                Some(json!(1)),
                NOT_A_MESSAGE,
            ),
            (r#"{"jsonrpc":"2.0","id":1}"#, Some(json!(1)), NOT_A_MESSAGE),
            (
                r#"{"jsonrpc":"2.0","id":"x","method":1}"#,
                Some(json!("x")),
                NOT_A_MESSAGE,
            ),
            (
                r#"{"jsonrpc":"2.0","id":2,"method":"m","params":[1]}"#,
                Some(json!(2)),
                WRONG_PARAMS,
            ),
            // These can't be an id, so they are not repeated.
            (
                r#"{"jsonrpc":"2.0","id":null,"method":"m"}"#,
                None,
                NOT_A_MESSAGE,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1.5,"method":"m"}"#,
                None,
                NOT_A_MESSAGE,
            ),
            (
                r#"{"jsonrpc":"2.0","id":{},"method":"m"}"#,
                None,
                NOT_A_MESSAGE,
            ),
        ] {
            let Message::Wrong { id: found, why } = read(text) else {
                panic!("{text} should be refused");
            };
            assert_eq!((found, why.code), (id, code), "{text}");
        }
    }

    #[test]
    fn answers_are_never_refused() {
        for (text, expected) in [
            (r#"{"jsonrpc":"2.0","id":null,"error":{}}"#, Err(json!({}))),
            (r#"{"jsonrpc":"2.0","error":5,"result":1}"#, Err(json!(5))),
            (r#"{"id":[],"result":null}"#, Ok(json!(null))),
        ] {
            let Message::Answer { result, .. } = read(text) else {
                panic!("not an answer: {text}");
            };
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn broken_and_hostile_texts() {
        let code = |text: &[u8]| parse(text).unwrap_err().code;
        for text in [
            "",
            "{",
            "nonsense",
            r#"{"a":1}x"#,
            "\u{feff}{}",
            r#""\ud800""#,
        ] {
            assert_eq!(code(text.as_bytes()), BROKEN, "{text}");
        }
        assert_eq!(code(b"\"\xff\""), BROKEN);
        // Deep nesting must not use up the stack.
        assert_eq!(code("[".repeat(1 << 20).as_bytes()), NOT_A_MESSAGE);
        assert_eq!(code("[".repeat(100_000).as_bytes()), BROKEN);
        // Very many small values must not use up the memory.
        let many = format!("[{}0]", "0,".repeat(1 << 20));
        assert_eq!(code(many.as_bytes()), NOT_A_MESSAGE);
    }

    #[test]
    fn long_texts_are_light() {
        // Commas and brackets in a text are no values, also after a quotation mark.
        let text = format!(r#"{{"a":"\"{}\\"}}"#, ",[{".repeat(1 << 20));
        assert!(weight(text.as_bytes()) < text.len() + 5 * WEIGHT_OF_VALUE);
        assert!(parse(text.as_bytes()).is_ok());
        assert_eq!(weight(b"[1,2,3]"), 7 + 4 * WEIGHT_OF_VALUE);
    }

    #[test]
    fn answers_as_text() {
        assert_eq!(
            result(&json!(1), json!({})).to_string(),
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#
        );
        let mut refusal = Refusal::new(BROKEN, "no");
        assert_eq!(
            error(None, &refusal).to_string(),
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"no"}}"#
        );
        refusal.data = Some(json!([1]));
        assert_eq!(
            error(Some(&json!("x")), &refusal).to_string(),
            r#"{"jsonrpc":"2.0","id":"x","error":{"code":-32700,"message":"no","data":[1]}}"#
        );
    }
}
