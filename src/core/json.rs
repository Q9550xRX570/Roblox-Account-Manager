//! JSON helpers that follow how the Python version reads and writes its files.

use serde_json::{Map, Value};

/// Two spaces per level, like `json.dumps(value, indent=2, ensure_ascii=False)`.
pub fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("plain values always serialize")
}

/// Whether Python would treat the value as true.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// Text of a field, or an empty string.
pub fn text<'a>(object: &'a Map<String, Value>, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A whole number that may be stored as text or as a float.
pub fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|n| n.is_finite() && n.abs() < 9.0e15)
                .map(|n| n.trunc() as i64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        Value::Bool(value) => Some(i64::from(*value)),
        _ => None,
    }
}

/// A finite number that may be stored as text.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        _ => None,
    }
    .filter(|number| number.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_from_text() {
        assert_eq!(integer(&json!(" 42 ")), Some(42));
        assert_eq!(integer(&json!(4.9)), Some(4));
        assert_eq!(integer(&json!("4.9")), None);
        assert_eq!(number(&json!("0.5")), Some(0.5));
        assert_eq!(number(&json!([1])), None);
    }

    #[test]
    fn python_truth() {
        for value in [
            json!(null),
            json!(0),
            json!(0.0),
            json!(""),
            json!([]),
            json!({}),
            json!(false),
        ] {
            assert!(!truthy(&value), "{value}");
        }
        for value in [json!(1), json!("no"), json!([0]), json!(true)] {
            assert!(truthy(&value), "{value}");
        }
    }
}
