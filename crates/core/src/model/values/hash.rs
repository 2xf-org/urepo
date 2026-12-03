//! BLAKE3 hashes, written `b3:<hex>`.

use std::borrow::Cow;
use std::fmt::{self, Display};
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::model::NameError;

/// A BLAKE3 hash of some bytes: a file, an archive, a captured output, or a
/// canonical document.
///
/// It prints as `b3:` followed by 64 lowercase hexadecimal digits, as every
/// document of urepo writes it, and [`Hash::hex`] gives the bare digits
/// that name a file of the store.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash([u8; 32]);

impl Hash {
    /// The prefix that names the algorithm in documents.
    pub const PREFIX: &'static str = "b3:";

    /// The hash of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// Constructs a hash directly from raw 32-byte BLAKE3 digest bytes.
    #[must_use]
    pub(crate) const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Parses 64 lowercase hexadecimal digits into a hash without allocating.
    #[must_use]
    pub(crate) fn from_hex_str(digits: &str) -> Option<Self> {
        if digits.len() != 64 || digits.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return None;
        }
        let hash = blake3::Hash::from_hex(digits).ok()?;
        Some(Self(*hash.as_bytes()))
    }

    /// The 64 lowercase hexadecimal digits, without the prefix or an
    /// allocation.
    pub(crate) fn digits(&self) -> impl std::ops::Deref<Target = str> {
        blake3::Hash::from_bytes(self.0).to_hex()
    }

    /// The 64 lowercase hexadecimal digits, without the prefix.
    #[must_use]
    pub fn hex(&self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }
}

impl FromStr for Hash {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = || NameError::new(text, "hash", "it is `b3:` and 64 lowercase hex digits");
        let digits = text.strip_prefix(Self::PREFIX).ok_or_else(refuse)?;
        Self::from_hex_str(digits).ok_or_else(refuse)
    }
}

impl Display for Hash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hex = blake3::Hash::from_bytes(self.0).to_hex();
        formatter.write_str(Self::PREFIX)?;
        formatter.write_str(hex.as_str())
    }
}

/// Debug output is the written form, which a failing assertion can be
/// compared with.
impl fmt::Debug for Hash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(self, formatter)
    }
}

impl Serialize for Hash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Hash {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Cow::<'de, str>::deserialize(deserializer)?;
        text.parse().map_err(D::Error::custom)
    }
}

/// The SHA-256 digest of `bytes`, as 64 lowercase hexadecimal digits: the
/// digest vendors publish for their archives and the remote store signs.
#[must_use]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};

    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_blake3_in_lower_case_hexadecimal() {
        assert_eq!(
            Hash::of(b"abc").to_string(),
            "b3:6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
    }

    #[test]
    fn a_hash_reads_back_what_it_prints() {
        let hash = Hash::of(b"urepo");
        let text = hash.to_string();
        assert!(text.starts_with("b3:") && text.len() == 67, "{text}");
        assert_eq!(text.parse::<Hash>().unwrap(), hash);
    }

    #[test]
    fn a_hash_without_its_prefix_or_digits_is_refused() {
        let digits = Hash::of(b"").hex();
        for text in [
            digits.clone(),
            format!("b3:{}", &digits[1..]),
            digits.to_uppercase(),
        ] {
            assert!(text.parse::<Hash>().is_err(), "{text} was accepted");
        }
    }
}
