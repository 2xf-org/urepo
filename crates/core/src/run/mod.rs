//! Running tasks: a task's variables, the walk over keys, the scheduler and
//! its five states, results, `why`, and the canary.
//!
//! Execution and caching rules:
//!
//! - `PATH` after the project's tools is a fixed list per operating system:
//!   rustup's `~/.cargo/bin`, then the system's folders. It is not part of
//!   the key, so machines with different programs there share records; pin
//!   what matters as a tool or an image.
//! - A task is not applicable on this platform when a tool its project
//!   resolves has no archive for the platform in the catalog, or when it
//!   waits for a task that is not applicable.
//! - The arguments after `--` go to the last command of each named task,
//!   quoted for `sh`; the tasks they wait for run as usual.
//! - `exclusive = true` is granted every processor, and `cpus` above the
//!   machine's count is granted the machine's count.
//! - `--fail-fast` stops the tasks still running, and every task that did
//!   not finish is blocked.
//! - A confirmation is asked when the task is about to run; a task that is
//!   current asks nothing.
//! - The canary runs the cached tasks with what they wait for, never a
//!   task with `cache = false` on its own.
//! - The machine class of a record is the platform and the processor count,
//!   such as `linux-x86_64-8cpu`.
//! - The key document of a task's last run or hit on this machine is kept
//!   in `.urepo/local/keys/<project>/<task>.json` for `urepo task why`.
//! - A run and the canary look keys up in the local store and then the
//!   remote prefixes. A dry run, `urepo task why` and `urepo task list` read only
//!   the local records, because a remote hit is copied into the local store
//!   and they write nothing.
//! - A confirmation refused, or missing a terminal, fails the task without
//!   keeping a failure in the store: nothing ran.
//!
//! `keys/` holds the key documents the walk joins, `execution/` running one task with its variables
//! and masked secrets, `commands/` the views of `urepo task run`, `why`, `list` and `urepo ci canary` and
//! the states they report, and the folder itself the scheduler, the survey of what is current, the
//! request of a run and its observer.

mod commands;
mod execution;
mod keys;
mod run_observer;
mod scheduler;
mod survey;
mod task_run_request;
mod walk;

// Views.
pub use commands::ci_canary_view::CiCanaryView;
pub use commands::task_list_view::TaskListView;
pub use commands::task_run_view::TaskRunView;
pub use commands::task_why_view::TaskWhyView;

// The types the views and the requests carry.
pub use commands::ci_canary_view::CanaryVerdict;
pub use commands::task_list_view::TaskStatusEntry;
pub use commands::task_run_view::{RunOutcome, TaskReport};
pub use commands::task_state::{Reason, TaskState};
pub use commands::task_why_view::{InputChangeKind, KeyChange};
pub use execution::task_variables::system_path;
pub use scheduler::Scheduler;
pub use task_run_request::{Confirmation, FailurePolicy, StoreUse, TaskRunRequest};

// Capability traits.
pub use run_observer::RunObserver;

// Exported for the suite, which tests these below the commands.
pub use commands::task_why_view::InputChange;
pub use keys::project_keys::{TaskKey, project_keys};
pub use run_observer::Unobserved;

pub(crate) use keys::project_keys::task_keys_on_any_platform;
