//! The key `after`, which `[environment.N]` sets and `[release.N]` may replace.

use serde::{Serialize, Serializer};
use toml_edit::Value;

use crate::config::reader::{Reader, STRING, Section};
use crate::model::EnvironmentName;

/// `after` as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    /// The environment a release follows.
    Environment(EnvironmentName),
    /// `false`: the release follows no environment, so its gate *after* is
    /// absent.
    Nothing,
}

/// Writes `after` as the file does: the environment's name, or `false`.
impl Serialize for After {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Environment(name) => name.serialize(serializer),
            Self::Nothing => serializer.serialize_bool(false),
        }
    }
}

impl After {
    /// The environment `after` names, when it names one.
    #[must_use]
    pub fn preceding(&self) -> Option<&EnvironmentName> {
        match self {
            Self::Environment(name) => Some(name),
            Self::Nothing => None,
        }
    }
}

/// Reads `after` of `section`: an environment's name, or `false`.
pub(crate) fn read(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<After> {
    match reader.item(section, "after")?.as_value() {
        Some(Value::Boolean(follows)) if !*follows.value() => Some(After::Nothing),
        Some(Value::Boolean(_)) => {
            reader.invalid(
                section,
                "after",
                "`after` names an environment, or is `false` for none",
            );
            None
        }
        Some(Value::String(_)) => reader.parsed(section, "after").map(After::Environment),
        _ => {
            reader.wrong_type(section, "after", STRING);
            None
        }
    }
}
