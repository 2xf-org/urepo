//! Where a run's progress goes while it happens. The core never prints.

use urepo_sys::Stream;

use crate::key::Key;
use crate::model::TaskAddress;
use crate::run::commands::task_run_view::TaskReport;

/// Follows a run as it happens: the command renders it, a test records it.
///
/// Every method has an empty default, so an observer implements only what
/// it shows. Tasks run together, so calls for different tasks interleave.
pub trait RunObserver: Send + Sync {
    /// A task with `confirm` asks a person: show `text` before the scheduler
    /// reads the answer from the terminal.
    fn confirm(&self, task: &TaskAddress, text: &str) {
        let _ = (task, text);
    }

    /// A task starts its commands.
    fn started(&self, task: &TaskAddress, key: &Key) {
        let _ = (task, key);
    }

    /// A task wrote output: whole lines, with every secret value masked.
    fn output(&self, task: &TaskAddress, stream: Stream, bytes: &[u8]) {
        let _ = (task, stream, bytes);
    }

    /// A task reached its final state in this run.
    fn settled(&self, report: &TaskReport) {
        let _ = report;
    }
}

/// An observer that shows nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unobserved;

impl RunObserver for Unobserved {}
