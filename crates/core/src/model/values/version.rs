//! Exact versions of `urepo` and of tools.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// An exact version of `urepo` or of a tool, such as `3.11.14` or `0.1.0`.
///
/// It starts with a digit and holds ASCII letters, digits, `.`, `-` and `+`.
/// A range or a wildcard (`^1`, `~1.2`, `>=1`, `1.x`, `*`) is refused, since
/// every pin is exact.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(String);

impl Version {
    /// The version of this `urepo`, which every crate of urepo shares, since
    /// they release together.
    ///
    /// # Panics
    ///
    /// Never: the crate's version is an exact version.
    #[must_use]
    pub fn urepo() -> Self {
        env!("CARGO_PKG_VERSION")
            .parse()
            .expect("the crate's version is an exact version")
    }

    /// The version as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Version {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = |reason: &str| NameError::new(text, "version", reason);
        if !text.starts_with(|character: char| character.is_ascii_digit()) {
            return Err(refuse("an exact version starts with a digit"));
        }
        let exact = text.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '+')
        });
        let wildcard = text
            .split(['.', '-', '+'])
            .any(|part| part.is_empty() || part.eq_ignore_ascii_case("x"));
        if !exact || wildcard {
            return Err(refuse("a version is exact, with no range or wildcard"));
        }
        Ok(Self(text.to_owned()))
    }
}

impl Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

text_serde!(Version);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exact_version_is_accepted() {
        for text in [
            "24.18.0",
            "3.11.14",
            "0.1.0",
            "202612.2.0",
            "1.0.0-rc.1",
            "1.2.3+build5",
        ] {
            assert!(text.parse::<Version>().is_ok(), "{text:?} was refused");
        }
    }

    #[test]
    fn a_range_or_a_wildcard_is_refused() {
        for text in [
            "", "^1.2", "~1.2", ">=1", "1.x", "1.*", "*", "1..2", "v1.2", "1.2 ",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text:?} was accepted");
        }
    }
}
