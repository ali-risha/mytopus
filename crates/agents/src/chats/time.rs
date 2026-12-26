//! Turns the many ways agents write down a time into one: RFC 3339 in UTC, in whole seconds.
//! Such times can be compared as text.

use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::macros::{datetime, format_description};
use time::{OffsetDateTime, UtcOffset};

/// A time outside this range comes from a wrong clock or a damaged file. No time is better than
/// a wrong one.
const EARLIEST: OffsetDateTime = datetime!(2000-01-01 0:00 UTC);
const LATEST: OffsetDateTime = datetime!(2100-01-01 0:00 UTC);

/// From a text such as `2026-05-01T10:00:00.123+02:00`.
pub fn from_text(text: &str) -> Option<String> {
    let time = OffsetDateTime::parse(text.trim(), &Rfc3339).ok()?;
    format(time.checked_to_offset(UtcOffset::UTC)?)
}

/// From seconds or milliseconds since 1970. Milliseconds are recognised by their size: as
/// seconds, they would be thousands of years away.
pub fn from_number(number: f64) -> Option<String> {
    let seconds = match number.abs() >= 1e11 {
        true => number / 1_000.0,
        false => number,
    };
    // Numbers that don't fit become the largest one that does, which is out of range.
    let time = OffsetDateTime::from_unix_timestamp(seconds.floor() as i64);
    format(time.ok()?)
}

/// From a JSON value that holds a text or a number.
pub fn from_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => from_text(text),
        Value::Number(number) => from_number(number.as_f64()?),
        _ => None,
    }
}

fn format(time: OffsetDateTime) -> Option<String> {
    if !(EARLIEST..LATEST).contains(&time) {
        return None;
    }
    time.format(format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second]Z"
    ))
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_forms_become_the_same_time() {
        let expected = Some("2026-05-01T08:00:00Z".to_string());
        assert_eq!(from_text("2026-05-01T08:00:00Z"), expected);
        assert_eq!(from_text(" 2026-05-01T10:00:00.987654321+02:00 "), expected);
        assert_eq!(from_number(1_777_622_400_999.0), expected);
        assert_eq!(from_number(1_777_622_400.5), expected);
        assert_eq!(from_value(&json!(1_777_622_400)), expected);
        assert_eq!(from_value(&json!(1_777_622_400_123_i64)), expected);
        assert_eq!(from_value(&json!("2026-05-01T08:00:00.1Z")), expected);
    }

    #[test]
    fn nonsense_is_no_time() {
        for text in [
            "",
            "yesterday",
            "2026-05-01",
            "9999-12-31T23:59:59-23:59",
            "0001-01-01T00:00:00+23:59",
        ] {
            assert_eq!(from_text(text), None, "{text}");
        }
        for number in [f64::NAN, f64::INFINITY, -1e300, 1e300, -5.0, 0.0, 5e12] {
            assert_eq!(from_number(number), None, "{number}");
        }
        assert_eq!(from_value(&json!(null)), None);
        assert_eq!(from_value(&json!([1])), None);
    }
}
