//! The gate settings the reconciler reads from the main branch, never from
//! the pull request under review.

use std::path::{Component, Path, PathBuf};

use urepo_sys::Sys;

use crate::config::{ConfigError, Configuration, FileProblems, Problem, ProjectFile, RootFile};
use crate::error::Error;
use crate::model::{Commit, Window};
use crate::release::capabilities::capabilities::Reach;
use crate::release::subject::Subject;

/// `approvals`, `approvers` and `window` of one release, as the root file
/// and the project file on the main branch resolve them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MainSettings {
    /// When a release may be applied.
    pub(crate) window: Option<Window>,
    /// How many approving reviews it needs; zero when the key is absent.
    pub(crate) approvals: u32,
    /// The accounts and teams whose reviews count.
    pub(crate) approvers: Vec<String>,
}

impl MainSettings {
    /// The settings of `subject` at `main`, the head of the main branch, or
    /// `None` when the main branch has no release table for it.
    pub(crate) async fn read(
        sys: &dyn Sys,
        capabilities: Reach<'_>,
        subject: &Subject<'_>,
        main: &Commit,
    ) -> Result<Option<Self>, Error> {
        let root_path = PathBuf::from(Configuration::ROOT_FILE);
        let Some(root) = read(sys, capabilities, main, &root_path, RootFile::parse).await? else {
            // A main branch from before the root file moved into `.urepo`.
            let old = PathBuf::from(Configuration::FILE_NAME);
            if capabilities.history.file(sys, main, &old).await?.is_some() {
                return Err(ConfigError::OldLayout { path: old }.into());
            }
            return Ok(None);
        };
        let Some(environment) = root.environment(&subject.environment.name) else {
            return Ok(None);
        };
        // The root project's tables are in the root file itself.
        let at_root = subject
            .project
            .folder
            .components()
            .all(|component| component == Component::CurDir);
        let project = if at_root {
            root.project.clone()
        } else {
            let project_path = Configuration::project_file_path(&subject.project.folder);
            read(sys, capabilities, main, &project_path, ProjectFile::parse).await?
        };
        let Some(project) = project else {
            return Ok(None);
        };
        let Some(table) = project
            .releases
            .iter()
            .find(|table| table.environment == subject.environment.name)
        else {
            return Ok(None);
        };
        let gates = table.gates.over(&environment.to_environment().gates);
        Ok(Some(Self {
            window: gates.window,
            approvals: gates.approvals,
            approvers: gates.approvers,
        }))
    }
}

/// Parses the file at `path` as it is at `commit`, or `None` when the
/// commit has no such file.
async fn read<T>(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    commit: &Commit,
    path: &Path,
    parse: fn(&str) -> Result<T, Vec<Problem>>,
) -> Result<Option<T>, Error> {
    let Some(text) = capabilities.history.file(sys, commit, path).await? else {
        return Ok(None);
    };
    let parsed = parse(&text).map_err(|problems| ConfigError::Problems {
        files: vec![FileProblems {
            path: path.to_path_buf(),
            problems,
        }],
    })?;
    Ok(Some(parsed))
}
