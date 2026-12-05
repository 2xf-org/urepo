//! Names written in a line of text.

/// The names joined by commas, or `none`.
pub(crate) fn list(names: &[impl ToString]) -> String {
    if names.is_empty() {
        return "none".to_owned();
    }
    names
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The number of trailing hex digits shown for a BLAKE3 hash in text output.
const SHORT_HASH_LEN: usize = 7;

/// The length of a `b3:` hash in bytes (`b3:` plus 64 hex digits).
const FULL_HASH_LEN: usize = 3 + 64;

/// Formats `value` as its last 7 hex digits when its display text is a `b3:` hash.
pub(crate) fn short_hash(value: &impl ToString) -> String {
    let text = value.to_string();
    short_hash_str(&text).to_owned()
}

/// Replaces every `b3:<64 hex>` hash in `text` with its last 7 hex digits.
pub(crate) fn shorten_hashes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(offset) = rest.find("b3:") {
        let (before, after) = rest.split_at(offset);
        out.push_str(before);
        if let Some((short, tail)) = split_hash(after) {
            out.push_str(short);
            rest = tail;
        } else {
            out.push_str("b3:");
            rest = &after[3..];
        }
    }
    out.push_str(rest);
    out
}

/// Returns the last 7 hex digits when `text` is exactly a `b3:` hash.
fn short_hash_str(text: &str) -> &str {
    match split_hash(text) {
        Some((short, "")) => short,
        _ => text,
    }
}

/// Splits a leading `b3:<64 hex>` hash (not followed by another hex digit) into
/// its last 7 hex digits and the remaining slice.
fn split_hash(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    if bytes.len() < FULL_HASH_LEN || !text.starts_with("b3:") {
        return None;
    }
    if !bytes[3..FULL_HASH_LEN].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    if bytes.get(FULL_HASH_LEN).is_some_and(u8::is_ascii_hexdigit) {
        return None;
    }
    Some((
        &text[FULL_HASH_LEN - SHORT_HASH_LEN..FULL_HASH_LEN],
        &text[FULL_HASH_LEN..],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_joined_by_commas() {
        assert_eq!(list(&["cargo", "uv"]), "cargo, uv");
    }

    #[test]
    fn no_names_are_none() {
        assert_eq!(list(&Vec::<String>::new()), "none");
    }

    #[test]
    fn full_blake3_hashes_shorten_to_their_last_seven_hex_digits() {
        let hash = "b3:ba6859ef38ec9a1ef6474ea1f70ef8a336007d68b4e9f6955923c51baffa1b9c";
        assert_eq!(short_hash(&hash), "ffa1b9c");
        assert_eq!(
            shorten_hashes(&format!(r#"{{"lib:build":"{hash}"}}"#)),
            r#"{"lib:build":"ffa1b9c"}"#
        );
        assert_eq!(shorten_hashes(&format!("3.13.2+{hash}")), "3.13.2+ffa1b9c");
        assert_eq!(shorten_hashes("b3:1234"), "b3:1234");
        assert_eq!(shorten_hashes(&format!("{hash}a")), format!("{hash}a"));
    }
}
