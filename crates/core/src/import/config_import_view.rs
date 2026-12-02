//! What `urepo config import mise` did with each tool, variable and task.

use std::path::PathBuf;

use serde::Serialize;

use crate::error::Exits;
use crate::model::{DryRun, relative_path};

/// The view of `urepo config import mise`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigImportView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether the files were written, or only decided.
    pub dry_run: DryRun,
    /// Each `[tools]` entry.
    pub tools: Vec<ToolOutcome>,
    /// Each `[env]` entry.
    pub variables: Vec<VariableOutcome>,
    /// Each task, including the tasks that are script files.
    pub tasks: Vec<TaskOutcome>,
    /// The files that were written or, in a dry run, would be.
    pub files: Vec<ChangedFile>,
    /// The tables of a `mise.toml` that the import does not read.
    pub ignored: Vec<IgnoredTable>,
    /// The root tasks whose names lost a colon.
    pub renames: Vec<RenamedTask>,
    /// How much is translated and how much remains to port by hand.
    pub summary: Summary,
}

/// What became of one entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Written to `key` of `file`.
    Translated {
        /// The file, relative to the workspace root.
        #[serde(serialize_with = "relative_path::serialize")]
        file: PathBuf,
        /// The key, such as `task.test` or `tools.node`.
        key: String,
    },
    /// `key` of `file` already exists, so the entry is left alone.
    AlreadyPresent {
        /// The file, relative to the workspace root.
        #[serde(serialize_with = "relative_path::serialize")]
        file: PathBuf,
        /// The key.
        key: String,
    },
    /// Not written: the person ports it by hand, for a reason in the
    /// vocabulary of urepo that says what urepo offers instead.
    ToPort {
        /// Why.
        reason: String,
    },
}

/// A `[tools]` entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolOutcome {
    /// The `mise.toml`, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub source: PathBuf,
    /// The tool.
    pub tool: String,
    /// What became of it.
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// An `[env]` entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VariableOutcome {
    /// The `mise.toml`, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub source: PathBuf,
    /// The variable.
    pub variable: String,
    /// What became of it.
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// A task of a `mise.toml`, or a script file that mise reads as one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TaskOutcome {
    /// The `mise.toml`, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub source: PathBuf,
    /// The task's name in mise.
    pub task: String,
    /// The task's address in urepo, when it has one.
    pub address: Option<String>,
    /// What became of it.
    #[serde(flatten)]
    pub outcome: Outcome,
    /// Keys of the mise task that were not carried because they do not
    /// change what the task does.
    pub notes: Vec<String>,
}

/// A file the import writes: a `urepo.toml`, or a script that a task runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedFile {
    /// The path relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub path: PathBuf,
    /// Whether the file is new.
    pub action: ChangeAction,
}

/// What happens to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeAction {
    /// A new file.
    Create,
    /// An existing file, edited in place.
    Edit,
}

/// A table of a `mise.toml` that has no counterpart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IgnoredTable {
    /// The `mise.toml`, relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub source: PathBuf,
    /// The table's name.
    pub table: String,
}

/// A root task whose name is not the mise name, because urepo reads a
/// colon as a project and then a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RenamedTask {
    /// The task's name in mise.
    pub task: String,
    /// The task's address in urepo.
    pub address: String,
}

/// What the import translated and what remains for a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Tasks written.
    pub tasks_translated: usize,
    /// Tasks to port by hand.
    pub tasks_to_port: usize,
    /// Tools written.
    pub tools_translated: usize,
    /// Tools to port by hand.
    pub tools_to_port: usize,
    /// Variables written.
    pub variables_translated: usize,
    /// Variables to port by hand.
    pub variables_to_port: usize,
    /// Entries that were already in urepo's files.
    pub already_present: usize,
    /// The tools of `mise.toml` that the catalog lacks, by name.
    pub tools_missing_from_catalog: Vec<String>,
    /// The entries left to port by hand: tasks, tools and variables.
    pub remaining: usize,
    /// A closing line for the command to print.
    pub closing: String,
}

/// Tallies `(translated, already_present, to_port)` over a sequence of outcomes.
fn tally<'outcome>(outcomes: impl Iterator<Item = &'outcome Outcome>) -> (usize, usize, usize) {
    let mut translated = 0;
    let mut present = 0;
    let mut to_port = 0;
    for outcome in outcomes {
        match outcome {
            Outcome::Translated { .. } => translated += 1,
            Outcome::AlreadyPresent { .. } => present += 1,
            Outcome::ToPort { .. } => to_port += 1,
        }
    }
    (translated, present, to_port)
}

impl Summary {
    /// The summary of `view`'s entries.
    pub(crate) fn of(view: &ConfigImportView, tools_missing_from_catalog: Vec<String>) -> Self {
        let (tools_translated, tools_present, tools_to_port) =
            tally(view.tools.iter().map(|entry| &entry.outcome));
        let (variables_translated, variables_present, variables_to_port) =
            tally(view.variables.iter().map(|entry| &entry.outcome));
        let (tasks_translated, tasks_present, tasks_to_port) =
            tally(view.tasks.iter().map(|entry| &entry.outcome));
        let remaining = tools_to_port + variables_to_port + tasks_to_port;
        let closing = if remaining == 0 {
            "`mise.toml` can be deleted: every entry is translated or already in urepo's files"
                .to_owned()
        } else {
            format!("`mise.toml` can be deleted once the {remaining} entries above are ported")
        };
        Self {
            tasks_translated,
            tasks_to_port,
            tools_translated,
            tools_to_port,
            variables_translated,
            variables_to_port,
            already_present: tools_present + variables_present + tasks_present,
            tools_missing_from_catalog,
            remaining,
            closing,
        }
    }
}

impl Exits for ConfigImportView {}
