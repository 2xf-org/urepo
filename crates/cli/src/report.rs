//! What a command prints, and its exit status.

use std::time::Duration;

use serde::Serialize;

use crate::failure::Failure;

/// What a command prints on standard output and on standard error, and its
/// exit status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    /// Standard output.
    pub(crate) out: String,
    /// Standard error: what did not go, with its fix.
    pub(crate) err: String,
    /// The exit status.
    pub(crate) status: u8,
}

impl Report {
    /// A report of `out` that succeeded.
    pub(crate) const fn of(out: String) -> Self {
        Self {
            out,
            err: String::new(),
            status: 0,
        }
    }

    /// A report of `value` as JSON that succeeded.
    pub(crate) fn json(value: &impl Serialize) -> Self {
        let mut out = serde_json::to_string_pretty(value).expect("a view is JSON");
        out.push('\n');
        Self::of(out)
    }
}

/// The result of a command.
pub(crate) type Outcome = Result<Report, Failure>;

/// A time as `run` shows it: whole seconds, such as `3s`, or minutes and
/// seconds, such as `1m4s`. A task that ran shows at least `1s`.
pub(crate) fn time(time: Duration) -> String {
    let seconds = ((time.as_millis() + 500) / 1000).max(1);
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m{}s", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_rounded_to_seconds() {
        assert_eq!(time(Duration::from_millis(300)), "1s");
        assert_eq!(time(Duration::from_millis(2600)), "3s");
        assert_eq!(time(Duration::from_secs(64)), "1m4s");
    }
}
