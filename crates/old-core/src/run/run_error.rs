//! Why a run of tasks ended without settling them all.

use thiserror::Error;
use urepo_sys::Signal;

use crate::error::{ExitStatus, Fault};
use crate::model::TaskAddress;

/// A run that did not finish.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RunError {
    /// A signal asked `urepo` to stop while these tasks ran; their processes
    /// were stopped with it, and nothing they did is recorded.
    #[error("{signal} stopped the run {}", while_running(running))]
    Stopped {
        /// The signal.
        signal: Signal,
        /// The tasks whose commands were running, in the order of the plan.
        running: Vec<TaskAddress>,
    },
}

/// What was running, as the end of the message.
fn while_running(running: &[TaskAddress]) -> String {
    if running.is_empty() {
        return "while no task was running".to_owned();
    }
    let names: Vec<String> = running.iter().map(ToString::to_string).collect();
    format!("while these tasks were running: {}", names.join(", "))
}

/// A stopped run ends with the signal's own status.
impl Fault for RunError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::Stopped { signal, .. } => ExitStatus::Stopped(*signal),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_run_names_what_was_running_and_exits_with_the_signal() {
        let error = RunError::Stopped {
            signal: Signal::Terminate,
            running: vec![
                "hub:build".parse().expect("an address"),
                "web:test".parse().expect("an address"),
            ],
        };
        assert_eq!(
            error.to_string(),
            "SIGTERM stopped the run while these tasks were running: hub:build, web:test"
        );
        assert_eq!(error.exit_status().code(), 143);
        let idle = RunError::Stopped {
            signal: Signal::Interrupt,
            running: Vec::new(),
        };
        assert_eq!(
            idle.to_string(),
            "SIGINT stopped the run while no task was running"
        );
    }
}
