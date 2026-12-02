//! Canonical JSON: keys sorted by their UTF-8 bytes, with no insignificant
//! whitespace.
//!
//! Key order does not depend on how `serde_json` stores its maps, so another
//! crate enabling `preserve_order` on `serde_json` cannot change a task key.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::Value;

use crate::model::Hash;

/// Adapter that feeds written bytes directly into a `blake3::Hasher`.
pub(crate) struct HashWriter<'hasher>(pub(crate) &'hasher mut blake3::Hasher);

impl Write for HashWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Encodes `value` as canonical JSON.
///
/// # Panics
///
/// When `value` cannot be serialized as JSON, such as a map whose keys are not
/// strings, which no type of the core produces.
pub(crate) fn to_string(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).expect("the documents of the core are JSON values");
    let mut bytes = Vec::with_capacity(256);
    write_value(&mut bytes, &value);
    String::from_utf8(bytes).expect("canonical JSON is valid UTF-8")
}

/// Computes the BLAKE3 hash of `value`'s canonical JSON without allocating the
/// full serialized output string.
///
/// # Panics
///
/// As [`to_string`].
pub(crate) fn hash(value: &impl Serialize) -> Hash {
    let value = serde_json::to_value(value).expect("the documents of the core are JSON values");
    let mut hasher = blake3::Hasher::new();
    write_value(&mut HashWriter(&mut hasher), &value);
    Hash::from_bytes(*hasher.finalize().as_bytes())
}

/// Writes `value` as a JSON-escaped string directly to `writer`.
pub(crate) fn write_json_str(writer: &mut impl Write, value: &str) {
    serde_json::to_writer(writer, value).expect("writing a JSON string cannot fail");
}

/// Writes `value` in canonical JSON form directly to `writer`.
fn write_value(writer: &mut impl Write, value: &Value) {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            serde_json::to_writer(writer, value).expect("writing a JSON primitive cannot fail");
        }
        Value::Array(items) => {
            let _ = writer.write_all(b"[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    let _ = writer.write_all(b",");
                }
                write_value(writer, item);
            }
            let _ = writer.write_all(b"]");
        }
        Value::Object(fields) => {
            let _ = writer.write_all(b"{");
            let sorted = fields
                .keys()
                .zip(fields.keys().skip(1))
                .all(|(left, right)| left.as_bytes() <= right.as_bytes());
            if sorted {
                for (index, (name, field)) in fields.iter().enumerate() {
                    if index > 0 {
                        let _ = writer.write_all(b",");
                    }
                    write_json_str(writer, name);
                    let _ = writer.write_all(b":");
                    write_value(writer, field);
                }
            } else {
                let mut entries: Vec<(&String, &Value)> = fields.iter().collect();
                entries.sort_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
                for (index, (name, field)) in entries.into_iter().enumerate() {
                    if index > 0 {
                        let _ = writer.write_all(b",");
                    }
                    write_json_str(writer, name);
                    let _ = writer.write_all(b":");
                    write_value(writer, field);
                }
            }
            let _ = writer.write_all(b"}");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keys_are_sorted_at_every_depth_without_white_space() {
        let value = json!({"b": [1, {"z": null, "a": "x y"}], "a": true, "é": 1, "B": 2});
        assert_eq!(
            to_string(&value),
            r#"{"B":2,"a":true,"b":[1,{"a":"x y","z":null}],"é":1}"#
        );
        assert_eq!(hash(&value), Hash::of(to_string(&value).as_bytes()));
    }

    #[test]
    fn strings_are_escaped_as_json() {
        assert_eq!(
            to_string(&json!({"a\"": "line\nend"})),
            r#"{"a\"":"line\nend"}"#
        );
    }
}
