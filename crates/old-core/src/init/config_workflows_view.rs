//! `urepo config workflows`: writing again the files an extension generates
//! from the configuration.

use std::path::PathBuf;

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::init::file_to_write::FileToWrite;
use crate::init::init_error::InitError;
use crate::model::{DryRun, relative_path};
use crate::session::Session;

/// The view of `urepo config workflows`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigWorkflowsView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether the files were written, or only decided.
    pub dry_run: DryRun,
    /// Each generated file, and what happens to it.
    pub entries: Vec<WorkflowEntry>,
}

/// A file of `urepo config workflows`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkflowEntry {
    /// The path relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub path: PathBuf,
    /// What happens to it.
    pub action: WorkflowAction,
}

/// What `urepo config workflows` does with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowAction {
    /// The file is new.
    Create,
    /// The file differs from what the configuration gives, and is replaced.
    Update,
    /// The file is what the configuration gives.
    Unchanged,
}

impl Exits for ConfigWorkflowsView {}

/// Writes each of `files` that the workspace lacks or holds with other
/// contents. With [`DryRun::On`] the view says the same and nothing is
/// written.
///
/// # Errors
///
/// When there is no workspace, or the world refuses to read or write a file.
pub fn workflows(
    session: &Session<'_>,
    files: &[FileToWrite],
    dry_run: DryRun,
) -> Result<ConfigWorkflowsView, Error> {
    let sys = session.sys();
    let root = &session.configuration()?.folder;
    let mut entries = Vec::new();
    for file in files {
        let full = root.join(&file.path);
        let refused = |source| InitError::Write {
            path: file.path.clone(),
            source,
        };
        let action = match sys.metadata(&full).map_err(refused)? {
            None => WorkflowAction::Create,
            Some(_) if sys.read(&full).map_err(refused)? == file.bytes => WorkflowAction::Unchanged,
            Some(_) => WorkflowAction::Update,
        };
        if dry_run == DryRun::Off && action != WorkflowAction::Unchanged {
            urepo_sys::replace(sys, &full, &file.bytes).map_err(refused)?;
        }
        entries.push(WorkflowEntry {
            path: file.path.clone(),
            action,
        });
    }
    Ok(ConfigWorkflowsView {
        v: 1,
        dry_run,
        entries,
    })
}
