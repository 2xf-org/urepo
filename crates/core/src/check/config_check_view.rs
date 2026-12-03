//! `urepo config check`: every check of a workspace, in one view of the files and
//! repository checks.

use futures::future;
use serde::Serialize;

use crate::check::check::{Check, CheckName, Findings, Strictness};
use crate::check::conditions::{agent_check, app_check, credentials_check, protection_check};
use crate::check::configuration::graph_check::Resolved;
use crate::check::configuration::lock_check::{LockCheck, UrepoScript};
use crate::check::configuration::project_checks::ProjectChecks;
use crate::check::configuration::{graph_check, image_check, store_check};
use crate::check::github::conditions::Conditions;
use crate::config::{Configuration, FileCheck};
use crate::error::Error;
use crate::error::{ExitStatus, Exits};
use crate::model::{Project, Version};
use crate::session::Session;

/// Every file checked, each with its problems, and the checks beyond parsing:
/// the graph, tools, lock, images, store, and GitHub release conditions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigCheckView {
    /// The version of the view.
    pub v: u32,
    /// How many problems the files and the checks have together, and with
    /// [`Strictness::Strict`] the items that were not checked; any makes the
    /// command exit with status 2.
    pub problems: usize,
    /// How many items the checks could not look at.
    pub unchecked: usize,
    /// What the items that were not checked count for.
    pub strictness: Strictness,
    /// The files, each with its problems, which may be none.
    pub files: Vec<FileCheck>,
    /// The checks that are not about a file, each by name, in the order they
    /// run.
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
    /// What the items that were not checked count for.
    pub strictness: Strictness,
    /// Read-only GitHub queries for release conditions and the urepo app.
    pub conditions: &'call dyn Conditions,
    /// The extension that checks images, which the core cannot name.
    pub images: &'call dyn ProjectChecks,
}

/// Runs every check of `urepo config check`: files, graph, tools and lock,
/// images, store, and, for a workspace with environments or the `github`
/// extension, GitHub release conditions including the urepo app.
/// Every problem is in the view, and so is every check that could not run. A
/// problem makes the view's `problems` greater than zero, which exits with
/// status 2; with [`Strictness::Strict`] so does a check that was not run.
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
        None => {
            let mut findings = Findings::default();
            findings
                .not_checked("everything else: the root file has problems, listed under the files");
            vec![findings.into_check(CheckName::Graph)]
        }
    };
    let found: usize = checks.iter().map(|check| check.problems.len()).sum();
    let unchecked = checks.iter().map(|check| check.not_checked.len()).sum();
    let in_files: usize = files.iter().map(|file| file.problems.len()).sum();
    let problems = in_files
        + found
        + match request.strictness {
            Strictness::Lenient => 0,
            Strictness::Strict => unchecked,
        };
    Ok(ConfigCheckView {
        v: 1,
        problems,
        unchecked,
        strictness: request.strictness,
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
    let conditions = request.conditions;
    let images = image_check::run(sys, request.images, &projects);
    let mut checks = vec![graph_check, tools, lock];
    checks.extend(images);
    // The GitHub release conditions matter to a workspace that releases: one with environments,
    // or with the `github` extension enabled.
    let releases = !workspace.environments.is_empty()
        || workspace
            .extensions
            .iter()
            .any(|extension| extension.as_str() == "github");
    if !releases {
        checks.extend(store_check::run(sys, &workspace.store).await);
        return checks;
    }
    let repository_checks = async {
        let repository = conditions.repository(sys).await;
        let repository = repository.as_ref();
        future::join(
            agent_check::run(sys, &workspace, graph, conditions, repository),
            protection_check::run(sys, &workspace, graph, conditions, repository),
        )
        .await
    };
    let (store, credentials, (agents, protection), app) = future::join4(
        store_check::run(sys, &workspace.store),
        credentials_check::run(sys, &workspace, graph, conditions),
        repository_checks,
        app_check::run(sys, conditions),
    )
    .await;
    checks.extend(store);
    checks.extend([credentials, agents, protection, app]);
    checks
}
