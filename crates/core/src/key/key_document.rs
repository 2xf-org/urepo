//! The canonical key document whose BLAKE3 hash identifies a task run.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use urepo_sys::Platform;

use crate::key::canonical;
use crate::key::key::Key;
use crate::key::tool_pin::ToolPin;
use crate::model::Hash;
use crate::model::{ImageName, PlatformScope, Supplier, TaskAddress, ToolName, VariableName};

/// Every input field that determines a task's identity.
///
/// Its canonical JSON hash is the task's [`Key`]. The scheduler fills it:
/// `run`, `secrets`, `ext`, and `platform` come from the
/// [`Task`](crate::model::Task), `inputs` from
/// [`InputFiles::hash`](crate::key::InputFiles::hash), and `after` and `images`
/// from the records of earlier tasks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyDocument {
    /// The version of this definition, [`KeyDocument::VERSION`]. It changes
    /// whenever the meaning of a field does.
    pub v: u32,
    /// The task.
    pub task: TaskAddress,
    /// The extension that supplied the task and its key schema, or
    /// `explicit`.
    pub ext: Supplier,
    /// The commands, exactly as written.
    pub run: Vec<String>,
    /// The `[env]` tables of the workspace and then of the project, the
    /// project's value winning.
    pub env: BTreeMap<VariableName, String>,
    /// The variables named in `pass` and their values from the caller, with
    /// `None` (`null`) for one the caller does not set.
    pub pass: BTreeMap<VariableName, Option<String>>,
    /// The variables named in `secrets`, by name only.
    pub secrets: BTreeSet<VariableName>,
    /// Each tool the project resolves.
    pub tools: BTreeMap<ToolName, ToolPin>,
    /// The platform the result is for.
    pub platform: KeyPlatform,
    /// The hash of the task's input files and the values extensions add.
    pub inputs: Hash,
    /// For each task in `after`, what of it the key depends on.
    pub after: BTreeMap<TaskAddress, After>,
    /// For each image in `images`, the key of the task that builds it.
    #[serde(serialize_with = "image_keys")]
    pub images: BTreeMap<ImageName, Key>,
}

impl KeyDocument {
    /// The current version of the key document.
    pub const VERSION: u32 = 1;

    /// The document as canonical JSON: keys sorted, UTF-8, no insignificant
    /// white space.
    #[must_use]
    pub fn to_canonical_json(&self) -> String {
        canonical::to_string(self)
    }

    /// The key: the BLAKE3 hash of the canonical JSON.
    #[must_use]
    pub fn key(&self) -> Key {
        Key::from_hash(canonical::hash(self))
    }
}

/// The `platform` field: the operating system and processor, or `any`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyPlatform {
    /// One result for this operating system and processor, such as
    /// `linux-x86_64`.
    Host(Platform),
    /// One result for every platform.
    Any,
}

impl KeyPlatform {
    /// The platform of a task with `scope` on the machine `host`.
    #[must_use]
    pub const fn of(scope: PlatformScope, host: Platform) -> Self {
        match scope {
            PlatformScope::Host | PlatformScope::Runner(_) => Self::Host(host),
            PlatformScope::Any => Self::Any,
        }
    }
}

impl Display for KeyPlatform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host(platform) => Display::fmt(platform, formatter),
            Self::Any => Display::fmt(&PlatformScope::Any, formatter),
        }
    }
}

impl Serialize for KeyPlatform {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// What a task's key takes from a task it runs after.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum After {
    /// The hash of the earlier task's outputs, for a task that declares
    /// outputs: its record's `outputs`. Written `out:b3:...`.
    Outputs(Hash),
    /// The earlier task's key, for a task without outputs. Written
    /// `key:b3:...`.
    Key(Key),
}

impl Display for After {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Outputs(hash) => write!(formatter, "out:{hash}"),
            Self::Key(key) => write!(formatter, "key:{key}"),
        }
    }
}

impl Serialize for After {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Serializes each image dependency key with the `key:` prefix (`key:b3:...`).
fn image_keys<S: Serializer>(
    images: &BTreeMap<ImageName, Key>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(images.len()))?;
    for (image, key) in images {
        map.serialize_entry(image, &After::Key(*key))?;
    }
    map.end()
}
