//! BLAKE3 hashes, of bytes and of canonical JSON: keys sorted by their UTF-8
//! bytes, with no white space.
//!
//! The order of keys does not depend on how `serde_json` stores its maps, so
//! a crate that turns on `preserve_order` cannot change a hash.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::Value;

/// The hash of `bytes`, as 64 lowercase hexadecimal digits.
pub(crate) fn bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// The hash of the canonical JSON of `value`.
///
/// # Panics
///
/// When `value` cannot be JSON, such as a map whose keys are not strings,
/// which no type of the core is.
pub(crate) fn json(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).expect("the documents of the core are JSON values");
    let mut hasher = blake3::Hasher::new();
    write_value(&mut HashWriter(&mut hasher), &value);
    hasher.finalize().to_hex().to_string()
}

/// Feeds written bytes into a hasher.
struct HashWriter<'hasher>(&'hasher mut blake3::Hasher);

impl Write for HashWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes `value` as canonical JSON to `writer`.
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
            let mut entries: Vec<(&String, &Value)> = fields.iter().collect();
            entries.sort_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
            let _ = writer.write_all(b"{");
            for (index, (name, field)) in entries.into_iter().enumerate() {
                if index > 0 {
                    let _ = writer.write_all(b",");
                }
                serde_json::to_writer(&mut *writer, name)
                    .expect("writing a JSON string cannot fail");
                let _ = writer.write_all(b":");
                write_value(writer, field);
            }
            let _ = writer.write_all(b"}");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn canonical(value: &Value) -> String {
        let mut written = Vec::new();
        write_value(&mut written, value);
        String::from_utf8(written).unwrap()
    }

    #[test]
    fn keys_are_sorted_at_every_depth_without_white_space() {
        let value = json!({"b": [1, {"z": null, "a": "x y"}], "a": true, "é": 1, "B": 2});
        assert_eq!(
            canonical(&value),
            r#"{"B":2,"a":true,"b":[1,{"a":"x y","z":null}],"é":1}"#
        );
        assert_eq!(json(&value), bytes(canonical(&value).as_bytes()));
    }

    #[test]
    fn strings_are_escaped_as_json() {
        assert_eq!(
            canonical(&json!({"a\"": "line\nend"})),
            r#"{"a\"":"line\nend"}"#
        );
    }
}
