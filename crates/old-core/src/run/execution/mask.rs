//! Hiding the values of a task's secrets in what it writes.

use std::cmp::Reverse;

/// What replaces a secret's value.
const MASK: &str = "***";

/// The values of a task's `secrets`, which never reach a view, an observer
/// or the store.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mask {
    /// The non-empty values, longest first, so that a value that contains
    /// another is masked whole.
    values: Vec<String>,
}

impl Mask {
    /// The mask of `values`.
    pub(crate) fn new(values: impl IntoIterator<Item = String>) -> Self {
        let mut values: Vec<String> = values
            .into_iter()
            .filter(|value| !value.is_empty())
            .collect();
        values.sort_by_key(|value| Reverse(value.len()));
        values.dedup();
        Self { values }
    }

    /// `bytes` with every value replaced. Without secrets the bytes pass as
    /// they are; with secrets they are read as UTF-8.
    pub(crate) fn apply(&self, bytes: &[u8]) -> Vec<u8> {
        if self.values.is_empty() {
            return bytes.to_vec();
        }
        let mut text = String::from_utf8_lossy(bytes).into_owned();
        for value in &self.values {
            text = text.replace(value.as_str(), MASK);
        }
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_masked_whole_even_inside_a_longer_one() {
        let mask = Mask::new(["abc".to_owned(), "abcdef".to_owned(), String::new()]);
        assert_eq!(mask.apply(b"x abcdef abc y"), b"x *** *** y");
    }
}
