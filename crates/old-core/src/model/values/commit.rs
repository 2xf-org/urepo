//! Git commits, as release files and deployment records name them.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// A git commit, as 4 to 64 lowercase hexadecimal digits, such as
/// `7c1e0d4a9b1f`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Commit(String);

impl Commit {
    /// The commit as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Commit {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let hexadecimal = text
            .chars()
            .all(|character| matches!(character, '0'..='9' | 'a'..='f'));
        if !hexadecimal || !(4..=64).contains(&text.len()) {
            return Err(NameError::new(
                text,
                "commit",
                "a commit is 4 to 64 lowercase hexadecimal digits",
            ));
        }
        Ok(Self(text.to_owned()))
    }
}

impl Display for Commit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

text_serde!(Commit);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_is_lowercase_hexadecimal() {
        assert!("7c1e0d4a9b1f".parse::<Commit>().is_ok());
        for text in ["", "abc", "7C1E0D4A", "7c1e0d4g", &"a".repeat(65)] {
            assert!(text.parse::<Commit>().is_err(), "{text:?} was accepted");
        }
    }
}
