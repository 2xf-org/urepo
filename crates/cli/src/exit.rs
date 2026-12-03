//! Process exit status codes for `urepo`.

use urepo_core::ExitStatus;

/// How a command ended. A view says whether a task failed or a gate held a
/// release; an error says whether the command or urepo is at fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    /// One of the five standard exit codes (0 through 4), or the status of
    /// the signal that stopped a run.
    Status(ExitStatus),
    /// The status of a program that `urepo tool run` ran, which is its own.
    Program(u8),
}

impl Exit {
    /// 0: the command did what it was asked.
    pub(crate) const SUCCESS: Self = Self::Status(ExitStatus::Success);
    /// 1: a task failed.
    pub(crate) const TASK_FAILED: Self = Self::Status(ExitStatus::TaskFailed);
    /// 2: the command or the configuration is wrong.
    pub(crate) const INVALID: Self = Self::Status(ExitStatus::Invalid);
    /// 4: urepo itself failed, or the world did.
    pub(crate) const FAILED: Self = Self::Status(ExitStatus::Failed);

    /// The process exit code.
    #[must_use]
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Status(status) => status.code(),
            Self::Program(status) => status,
        }
    }

    /// Lower-case status label for an outcome.
    #[must_use]
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::Status(ExitStatus::Success) => "ok",
            Self::Status(ExitStatus::TaskFailed) | Self::Program(_) => "failed",
            Self::Status(ExitStatus::Invalid) => "invalid",
            Self::Status(ExitStatus::Held) => "held",
            Self::Status(ExitStatus::Failed) => "error",
            Self::Status(ExitStatus::Stopped(_)) => "stopped",
        }
    }

    /// How a program that ran ended: success for status 0, its own status
    /// otherwise, and a failure of urepo for a signal or a status that
    /// does not fit in a byte.
    #[must_use]
    pub(crate) fn of_program(exit: urepo_sys::Exit) -> Self {
        match exit.status.map(u8::try_from) {
            Some(Ok(0)) => Self::SUCCESS,
            Some(Ok(status)) => Self::Program(status),
            _ => Self::FAILED,
        }
    }
}

impl From<ExitStatus> for Exit {
    fn from(status: ExitStatus) -> Self {
        Self::Status(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_exit_has_the_code_of_section_11() {
        let codes: Vec<u8> = [
            Exit::SUCCESS,
            Exit::TASK_FAILED,
            Exit::INVALID,
            Exit::from(ExitStatus::Held),
            Exit::FAILED,
        ]
        .into_iter()
        .map(Exit::code)
        .collect();
        assert_eq!(codes, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_program_ends_the_command_with_its_own_status() {
        let ended = |status| Exit::of_program(urepo_sys::Exit { status });
        assert_eq!(ended(Some(0)), Exit::SUCCESS);
        assert_eq!(ended(Some(7)).code(), 7);
        assert_eq!(ended(None), Exit::FAILED);
        assert_eq!(ended(Some(256)), Exit::FAILED);
    }

    #[test]
    fn each_core_status_keeps_its_code() {
        for status in [
            ExitStatus::Success,
            ExitStatus::TaskFailed,
            ExitStatus::Invalid,
            ExitStatus::Held,
            ExitStatus::Failed,
        ] {
            assert_eq!(Exit::from(status).code(), status.code());
        }
    }

    #[test]
    fn a_success_is_ok_and_a_wrong_file_is_invalid() {
        assert_eq!(Exit::SUCCESS.word(), "ok");
        assert_eq!(Exit::INVALID.word(), "invalid");
    }
}
