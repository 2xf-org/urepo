//! `urepo config check`: every check of a workspace, in one view of the files and
//! the checks beyond them.

use serde::Serialize;

use crate::check::check::Check;
use crate::check::configuration::graph_check::Resolved;
use crate::check::configuration::lock_check::{LockCheck, UrepoScript};
use crate::check::configuration::project_checks::ProjectChecks;
use crate::check::configuration::{graph_check, image_check};
use crate::config::{Configuration, FileCheck};
use crate::error::Error;
use crate::error::{ExitStatus, Exits};
use crate::model::{Project, Version};
use crate::session::Session;

/// Every file checked, each with its problems, and the checks beyond parsing:
/// the graph, tools, lock, and images.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigCheckView {
    /// The version of the view.
    pub v: u32,
    /// How many problems the files and the checks have together; any makes
    /// the command exit with status 2.
    pub problems: usize,
    /// The files, each with its problems, which may be none.
    pub files: Vec<FileCheck>,
    /// The checks that are not about a file, each by name, in the order they
    /// run. None run while the root file has problems.
    pub checks: Vec<Check>,
}

/// 2 when the files or the checks have a problem.
impl Exits for ConfigCheckView {
    fn exit_status(&self) -> ExitStatus {
        if self.problems > 0 {
            ExitStatus::Invalid
        } else {
            ExitStatus::Success
        }
    }
}

/// What one run of `urepo config check` needs beyond the session.
#[derive(Clone, Copy)]
pub struct ConfigCheckRequest<'call> {
    /// The version of the `urepo` that runs.
    pub running: &'call Version,
    /// The extension that checks images, which the core cannot name.
    pub images: &'call dyn ProjectChecks,
}

/// Runs every check of `urepo config check`: files, graph, tools and lock,
/// and images. It reads only the workspace. A problem makes the view's
/// `problems` greater than zero, which exits with status 2.
///
/// # Errors
///
/// When there is no workspace or a file cannot be read.
pub async fn workspace(
    session: &Session<'_>,
    request: &ConfigCheckRequest<'_>,
) -> Result<ConfigCheckView, Error> {
    let (mut files, configuration) = session.checked_configuration()?;
    let checks = match configuration {
        Some(configuration) => checks(session, request, configuration, &mut files).await,
        None => Vec::new(),
    };
    let problems = files.iter().map(|file| file.problems.len()).sum::<usize>()
        + checks
            .iter()
            .map(|check| check.problems.len())
            .sum::<usize>();
    Ok(ConfigCheckView {
        v: 1,
        problems,
        files,
        checks,
    })
}

/// Every check of a configuration that loaded, in the order of the view.
/// The project files the graph found problems in are added to `files`.
async fn checks(
    session: &Session<'_>,
    request: &ConfigCheckRequest<'_>,
    configuration: &Configuration,
    files: &mut Vec<FileCheck>,
) -> Vec<Check> {
    let Resolved {
        graph,
        check: graph_check,
        files: project_files,
    } = graph_check::resolve(session).await;
    let sys = session.sys();
    files.extend(project_files);
    let workspace = configuration.workspace();
    let projects: Vec<&Project> = graph.iter().flat_map(|graph| graph.projects()).collect();
    let script = match sys.metadata(&workspace.folder.join("urepo")) {
        Ok(Some(_)) => UrepoScript::Present,
        Ok(None) | Err(_) => UrepoScript::Absent,
    };
    let [tools, lock] = LockCheck {
        configuration,
        workspace: &workspace,
        projects: &projects,
        platform: sys.platform(),
        running: request.running,
        script,
    }
    .run();
    let mut checks = vec![graph_check, tools, lock];
    checks.extend(image_check::run(sys, request.images, &projects));
    checks
}
