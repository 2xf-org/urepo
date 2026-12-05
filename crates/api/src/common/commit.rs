//! A git commit.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// A git commit, as 4 to 64 lowercase hexadecimal digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Commit(String);

/// Text that is not a commit.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{text:?} is not a commit: a commit is 4 to 64 lowercase hexadecimal digits\n  fix: write a commit as git log shows it, such as 8d2c7f0"
)]
pub struct CommitError {
    /// The text as given.
    pub text: String,
}

impl Commit {
    /// The commit as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first seven digits, as urepo prints a commit.
    #[must_use]
    pub fn short(&self) -> &str {
        self.0.get(..7).unwrap_or(&self.0)
    }
}

impl FromStr for Commit {
    type Err = CommitError;

    fn from_str(text: &str) -> Result<Self, CommitError> {
        let hexadecimal = text
            .chars()
            .all(|character| matches!(character, '0'..='9' | 'a'..='f'));
        if hexadecimal && (4..=64).contains(&text.len()) {
            Ok(Self(text.to_owned()))
        } else {
            Err(CommitError {
                text: text.to_owned(),
            })
        }
    }
}

impl Display for Commit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Serialize for Commit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Commit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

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

    #[test]
    fn a_commit_prints_short_as_seven_digits() {
        let commit: Commit = "3e1f0c2a9b".parse().unwrap();
        assert_eq!(commit.short(), "3e1f0c2");
        let commit: Commit = "3e1f".parse().unwrap();
        assert_eq!(commit.short(), "3e1f");
    }
}
