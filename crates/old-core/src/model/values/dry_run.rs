//! Whether a command applies changes or only previews them (`--dry-run`).

use serde::{Serialize, Serializer};

/// Whether a command that would change something changes it, or only
/// decides everything and returns the view it would have returned. In JSON
/// it is the boolean `dry_run`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DryRun {
    /// Change what the command changes.
    #[default]
    Off,
    /// Decide everything and change nothing.
    On,
}

/// `--dry-run` given is [`DryRun::On`].
impl From<bool> for DryRun {
    fn from(dry_run: bool) -> Self {
        if dry_run { Self::On } else { Self::Off }
    }
}

/// Writes `true` for [`DryRun::On`] and `false` for [`DryRun::Off`].
impl Serialize for DryRun {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(*self == Self::On)
    }
}
