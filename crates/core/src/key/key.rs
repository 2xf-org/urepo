//! The key of a task.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::model::Hash;
use crate::model::NameError;

/// The BLAKE3 hash of a task's [`KeyDocument`](crate::key::KeyDocument). Two tasks
/// with equal keys are the same work.
///
/// A key is a [`Hash`](struct@Hash) with its own type, so that it cannot be mistaken for
/// the hash of outputs. It prints with the `b3:` prefix, as a record holds it; [`Key::hex`] gives the bare digits that name its record's
/// file.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(Hash);

impl Key {
    /// The key whose hash is `hash`.
    #[must_use]
    pub const fn from_hash(hash: Hash) -> Self {
        Self(hash)
    }

    /// The hash the key is.
    #[must_use]
    pub const fn hash(&self) -> Hash {
        self.0
    }

    /// The 64 lowercase hexadecimal digits, without the prefix.
    #[must_use]
    pub fn hex(&self) -> String {
        self.0.hex()
    }
}

impl FromStr for Key {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        text.parse().map(Self)
    }
}

impl Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.0, formatter)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Key({})", self.0)
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Hash::deserialize(deserializer).map(Self)
    }
}
