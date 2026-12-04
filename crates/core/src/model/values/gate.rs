//! The gates of a release.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// A gate that a release passes before it is applied. The set is fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gate {
    /// Every cached task of the project and of the projects it depends on
    /// has a trusted record for the target commit.
    Checks,
    /// The target commit is or was live in the preceding environment.
    After,
}

impl Gate {
    /// Both release gates in evaluation order.
    pub const ALL: [Self; 2] = [Self::Checks, Self::After];

    /// The gate as `--override` writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checks => "checks",
            Self::After => "after",
        }
    }

    /// Whether a request may waive the gate. Only *after* can be waived.
    #[must_use]
    pub const fn waivable(self) -> bool {
        matches!(self, Self::After)
    }
}

impl FromStr for Gate {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        Self::ALL
            .into_iter()
            .find(|gate| gate.as_str() == text)
            .ok_or_else(|| NameError::new(text, "gate", "a gate is `checks` or `after`"))
    }
}

impl Display for Gate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

text_serde!(Gate);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_after_can_be_waived() {
        let waivable: Vec<Gate> = Gate::ALL
            .into_iter()
            .filter(|gate| gate.waivable())
            .collect();
        assert_eq!(waivable, [Gate::After]);
    }

    #[test]
    fn a_gate_reads_as_it_prints() {
        for gate in Gate::ALL {
            assert_eq!(gate.to_string().parse::<Gate>().unwrap(), gate);
        }
        assert!("window".parse::<Gate>().is_err());
    }
}
