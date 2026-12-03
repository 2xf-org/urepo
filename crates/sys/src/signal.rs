//! The signals that ask `urepo` to stop.

use std::fmt::{self, Display};

/// A request to stop that `urepo` received from outside: a person at the
/// terminal, or the service that runs it, such as a CI job being cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    /// `SIGINT`: Ctrl-C at a terminal, on Windows as well.
    Interrupt,
    /// `SIGTERM`, which services send to end a process, and Ctrl-Break on
    /// Windows.
    Terminate,
}

impl Signal {
    /// The exit status of a process the signal ended, by the shell's
    /// convention: 128 and the signal's number, so 130 for `SIGINT` and
    /// 143 for `SIGTERM`.
    #[must_use]
    pub const fn exit_status(self) -> u8 {
        match self {
            Self::Interrupt => 130,
            Self::Terminate => 143,
        }
    }
}

/// The signal's name, such as `SIGTERM`.
impl Display for Signal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Interrupt => "SIGINT",
            Self::Terminate => "SIGTERM",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_signal_exits_with_128_and_its_number() {
        assert_eq!(Signal::Interrupt.exit_status(), 128 + 2);
        assert_eq!(Signal::Terminate.exit_status(), 128 + 15);
        assert_eq!(Signal::Terminate.to_string(), "SIGTERM");
    }
}
