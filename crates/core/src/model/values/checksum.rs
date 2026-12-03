//! SHA-256 checksums of tool archives, written `sha256:<hex>`.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::{Serialize, Serializer};

use crate::model::NameError;
use crate::model::values::hash::sha256_hex;

/// The SHA-256 digest of a tool's archive, the digest vendors publish beside
/// their archives. It prints as `sha256:` followed by 64 lowercase
/// hexadecimal digits, as the lock file and task keys write it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Checksum(String);

impl Checksum {
    /// The prefix that names the algorithm.
    pub const PREFIX: &'static str = "sha256:";

    /// The checksum of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(sha256_hex(bytes))
    }

    /// The checksum of 64 hexadecimal digits in either case, as a vendor's
    /// checksum file writes them, or `None` when `digits` are not that.
    #[must_use]
    pub fn from_hex(digits: &str) -> Option<Self> {
        (digits.len() == 64 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| Self(digits.to_ascii_lowercase()))
    }

    /// The 64 lowercase hexadecimal digits, without the prefix.
    #[must_use]
    pub fn hex(&self) -> &str {
        &self.0
    }
}

impl FromStr for Checksum {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        text.strip_prefix(Self::PREFIX)
            .filter(|digits| !digits.bytes().any(|byte| byte.is_ascii_uppercase()))
            .and_then(Self::from_hex)
            .ok_or_else(|| {
                NameError::new(
                    text,
                    "checksum",
                    "it is `sha256:` and 64 lowercase hexadecimal digits",
                )
            })
    }
}

impl Display for Checksum {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", Self::PREFIX, self.0)
    }
}

/// Debug output is the written form, which a failing assertion can be
/// compared with.
impl fmt::Debug for Checksum {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(self, formatter)
    }
}

impl Serialize for Checksum {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checksum_is_sha256_in_lower_case_hexadecimal() {
        let checksum = Checksum::of(b"abc");
        assert_eq!(
            checksum.to_string(),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(checksum.to_string().parse::<Checksum>(), Ok(checksum));
    }

    #[test]
    fn a_checksum_without_its_prefix_or_digits_is_refused() {
        let digits = Checksum::of(b"").hex().to_owned();
        for text in [
            digits.clone(),
            format!("b3:{digits}"),
            format!("sha256:{}", &digits[1..]),
            format!("sha256:{}", digits.to_uppercase()),
        ] {
            assert!(text.parse::<Checksum>().is_err(), "{text} was accepted");
        }
        assert_eq!(
            Checksum::from_hex(&digits.to_uppercase()).map(|checksum| checksum.hex().to_owned()),
            Some(digits)
        );
    }
}
