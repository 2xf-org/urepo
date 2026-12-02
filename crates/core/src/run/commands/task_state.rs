//! The state of a task and the reason for it, which `urepo task run`, `urepo task list`, `urepo task
//! why` and `urepo ci result` report.

use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};
use urepo_sys::Exit;

use crate::model::{TaskAddress, ToolName, Version};
use crate::run::keys::keying::Unsupported;

/// The state of a task. A run reports each task in exactly one of the first
/// five; a dry run, `urepo task list` and `urepo task why` report
/// `current`, `stale`, `waiting`, `not_applicable` or `key_unknown`, and
/// `urepo task list` also `failed` for a key whose last run here failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// It ran and succeeded.
    Ran,
    /// Its key has a record, so it did not run.
    Current,
    /// It ran and failed, or could not start.
    Failed,
    /// A task it waits for failed, or `--fail-fast` stopped the run.
    Blocked,
    /// It cannot run on this platform.
    NotApplicable,
    /// A dry run: its key has no record, so it would run.
    Stale,
    /// A dry run: its key depends on the outputs of a task that would run.
    Waiting,
    /// A dry run: its key cannot be computed yet, because a tool its
    /// project needs is not in the lock file. A run fails such a task.
    KeyUnknown,
}

/// Why a task is in its state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Reason {
    /// A record under its key satisfied it.
    Recorded,
    /// No record under its key.
    Unrecorded,
    /// A record exists under its key, but a required path on disk is absent.
    Missing {
        /// The missing path, relative to the workspace root.
        path: String,
    },
    /// `--all` or the canary ignores the store.
    StoreIgnored,
    /// It sets `cache = false`, so it always runs.
    Uncached,
    /// Arguments after `--` made it partial.
    Partial,
    /// A command exited with this status, or a signal ended it (`null`).
    Exited {
        /// The exit status.
        status: Option<i32>,
    },
    /// Its process could not be started or followed.
    Lost {
        /// What the world reported.
        reason: String,
    },
    /// A person answered its confirmation with something other than `yes`.
    NotConfirmed,
    /// It needs a confirmation, there is no terminal, and `--yes` was not
    /// given.
    NoTerminal,
    /// It waits for a task that failed or was blocked.
    Blocked {
        /// The failed task that blocks it.
        by: TaskAddress,
    },
    /// `--fail-fast` stopped the run before it finished.
    Stopped {
        /// The first task that failed.
        by: TaskAddress,
    },
    /// A dry run: it waits for the outputs of these tasks, which would run.
    Waiting {
        /// The tasks.
        on: Vec<TaskAddress>,
    },
    /// A tool of its project has no archive for this platform.
    Unsupported(Unsupported),
    /// It waits for a task that is not applicable on this platform.
    Inherited {
        /// That task.
        from: TaskAddress,
    },
    /// A tool of its project is not in the lock file, so its key, which
    /// holds the hash of the tool's archive, cannot be computed; or it is
    /// locked but not installed, so the task cannot run.
    ToolMissing {
        /// The tool.
        tool: ToolName,
        /// The version the project resolves.
        version: Version,
        /// What is missing.
        missing: MissingTool,
    },
}

/// What a task lacks of a tool its project needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingTool {
    /// The lock file has no archive of it for this platform.
    NotLocked,
    /// The lock file has it, and it is not unpacked on this machine.
    NotInstalled,
}

impl TaskState {
    /// Text label for the state: the five run states plus the two dry-run
    /// states (`stale` and `waiting`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Current => "current",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
            Self::NotApplicable => "not applicable on this platform",
            Self::Stale => "stale",
            Self::Waiting => "waiting",
            Self::KeyUnknown => "key unknown",
        }
    }
}

impl Display for TaskState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why a task is in its state, as a phrase that follows the task's address.
impl Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Recorded => formatter.write_str("a record exists under its key"),
            Self::Unrecorded => formatter.write_str("no record under its key"),
            Self::Missing { path } => write!(formatter, "missing {path}"),
            Self::StoreIgnored => formatter.write_str("the store is ignored"),
            Self::Uncached => formatter.write_str("cache is false, so it always runs"),
            Self::Partial => formatter.write_str("arguments after -- make the run partial"),
            Self::Exited { status } => Exit { status: *status }.fmt(formatter),
            Self::Lost { reason } => formatter.write_str(reason),
            Self::NotConfirmed => formatter.write_str("its confirmation was not answered yes"),
            Self::NoTerminal => {
                formatter.write_str("it needs a confirmation and there is no terminal; pass --yes")
            }
            Self::Blocked { by } => write!(formatter, "waits for {by}, which did not succeed"),
            Self::Stopped { by } => write!(formatter, "stopped after {by} failed"),
            Self::Waiting { on } => {
                let on: Vec<String> = on.iter().map(ToString::to_string).collect();
                write!(formatter, "waits for the outputs of {}", on.join(", "))
            }
            Self::Unsupported(unsupported) => write!(
                formatter,
                "{} {} has no archive for {}",
                unsupported.tool, unsupported.version, unsupported.platform
            ),
            Self::Inherited { from } => {
                write!(formatter, "waits for {from}, which is not applicable here")
            }
            Self::ToolMissing {
                tool,
                version,
                missing: MissingTool::NotLocked,
            } => write!(
                formatter,
                "{tool} {version} is not in .urepo/urepo.lock, and the key needs the hash of its \
                 archive; run `urepo tool install`"
            ),
            Self::ToolMissing {
                tool,
                version,
                missing: MissingTool::NotInstalled,
            } => write!(
                formatter,
                "{tool} {version} is not installed; run `urepo tool install`"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_states_read_as_the_specification_names_them() {
        let words: Vec<String> = [
            TaskState::Ran,
            TaskState::Current,
            TaskState::Failed,
            TaskState::Blocked,
            TaskState::NotApplicable,
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        assert_eq!(
            words,
            [
                "ran",
                "current",
                "failed",
                "blocked",
                "not applicable on this platform"
            ]
        );
    }

    #[test]
    fn a_reason_names_the_tasks_it_waits_for() {
        let reason = Reason::Waiting {
            on: vec!["core:build".parse().unwrap(), "web:build".parse().unwrap()],
        };
        assert_eq!(
            reason.to_string(),
            "waits for the outputs of core:build, web:build"
        );
    }

    #[test]
    fn an_unlocked_tool_says_why_the_key_is_unknown_and_what_to_run() {
        let reason = Reason::ToolMissing {
            tool: "node".parse().unwrap(),
            version: "24.18.0".parse().unwrap(),
            missing: MissingTool::NotLocked,
        };
        assert_eq!(
            reason.to_string(),
            "node 24.18.0 is not in .urepo/urepo.lock, and the key needs the hash of its archive; \
             run `urepo tool install`"
        );
        assert_eq!(
            serde_json::to_value(&reason).unwrap(),
            serde_json::json!({
                "why": "tool_missing",
                "tool": "node",
                "version": "24.18.0",
                "missing": "not_locked"
            })
        );
    }

    #[test]
    fn the_json_of_a_state_keeps_its_name() {
        assert_eq!(
            serde_json::to_string(&TaskState::NotApplicable).unwrap(),
            r#""not_applicable""#
        );
    }
}
