//! `urepo ci apply --list`: the releases to apply now, as a matrix for the
//! jobs that apply them, the status of every release, and the releases a
//! gate or a failed attempt holds.

use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Serialize;

use crate::actions;
use crate::error::{Error, ExitStatus, Exits};
use crate::model::{Commit, EnvironmentName, ProjectName};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::commands::release_status_view::{self, ReleaseStatusRow};
use crate::release::reconciler::hold::Hold;
use crate::release::reconciler::survey;
use crate::release::request::Scope;
use crate::release::subject::Subject;
use crate::session::Session;

/// The view of `urepo ci apply --list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiApplyListView {
    /// The version of the view.
    pub v: u32,
    /// Each release whose desired commit is not live, whose gates pass, and
    /// that no failed attempt holds, by project and then in chain order.
    pub releases: Vec<PendingRelease>,
    /// Each release whose desired commit is not live and that something
    /// holds.
    pub held: Vec<HeldRelease>,
    /// Every release, as `urepo release status` shows it.
    pub status: Vec<ReleaseStatusRow>,
    /// Why the request that `--request` names releases nothing for a
    /// project, one sentence for each such release. Any makes the command
    /// exit with status 3.
    pub refused: Vec<String>,
    /// The file `GITHUB_OUTPUT` names, to which the line
    /// `releases=<matrix>` was appended, when the variable is set.
    pub github_output: Option<PathBuf>,
    /// The file `GITHUB_STEP_SUMMARY` names, to which the status of every
    /// release was appended, when the variable is set.
    pub step_summary: Option<PathBuf>,
}

/// The name of the step output that holds the matrix.
const OUTPUT: &str = "releases";

/// One matrix entry: the job that applies one release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PendingRelease {
    /// The project.
    pub project: ProjectName,
    /// The environment.
    #[serde(rename = "env")]
    pub environment: EnvironmentName,
    /// What `urepo ci apply` takes: the release address, `project@environment`.
    pub id: String,
    /// The concurrency group of the job: `urepo-<environment>-<project>`.
    pub group: String,
    /// The runner label of the job, the release table's `runner`.
    pub runner: String,
}

/// A release that a gate or a failed attempt holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HeldRelease {
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The desired commit.
    pub desired: Commit,
    /// The first gate that holds it, or the failed attempt.
    pub held_by: Hold,
}

/// The releases whose desired commit is not live, split into those whose
/// gates pass now and those a gate or a failed attempt holds, with the status
/// of every release.
///
/// The list says only which releases to run. Each `urepo ci apply <id>`
/// computes its desired commit, its live commit and its gates again inside
/// its concurrency group, so nothing computed here is trusted later.
///
/// `requested` is the scope of the request the caller serves, when a request
/// started it. A release of that scope that something holds, or one project's
/// request that desires nothing, is then `refused`, so the caller fails where
/// the person who asked looks. Every other release is listed all the same.
///
/// When `GITHUB_OUTPUT` is set, the line `releases=<json>` is appended to
/// it, the JSON being the list of releases to apply. When
/// `GITHUB_STEP_SUMMARY` is set, a table of every release and the reason of
/// each held one are appended to it.
///
/// # Errors
///
/// When the forge, the history or the store fails to answer, or an output
/// file cannot be written.
///
/// # Panics
///
/// Never: the matrix is names and strings, which is JSON.
pub async fn ci_apply_list(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    requested: Option<&Scope>,
) -> Result<CiApplyListView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let main = survey::main_head(sys, graph, reach).await?;
    let mut releases = Vec::new();
    let mut held = Vec::new();
    let mut status = Vec::new();
    let mut refused = Vec::new();
    for subject in Subject::all(graph) {
        let row = release_status_view::row(sys, graph, reach, &subject, &main).await?;
        let address = subject.address();
        let asked = requested.filter(|scope| scope.covers(&address));
        match (&row.desired, &row.held_by) {
            (Some(desired), Some(hold)) => {
                if asked.is_some() {
                    refused.push(format!("{address}: {}", hold.reason()));
                }
                held.push(HeldRelease {
                    project: address.project,
                    environment: address.environment,
                    desired: desired.clone(),
                    held_by: hold.clone(),
                });
            }
            (Some(desired), None) if row.live.as_ref() != Some(desired) => {
                releases.push(PendingRelease {
                    group: format!("urepo-{}-{}", address.environment, address.project),
                    id: address.to_string(),
                    project: address.project,
                    environment: address.environment,
                    runner: subject.table.runner.clone(),
                });
            }
            (None, _) => {
                if let Some(reason) = &row.reason
                    && asked.is_some_and(|scope| scope.project.is_some())
                {
                    refused.push(format!("{address}: nothing to release: {reason}"));
                }
            }
            (Some(_), None) => {}
        }
        status.push(row);
    }
    let matrix = serde_json::to_string(&releases).expect("the matrix is JSON");
    let github_output = actions::append_output(sys, OUTPUT, &matrix)?;
    let step_summary = if status.is_empty() {
        None
    } else {
        actions::append_summary(sys, &summary(&status))?
    };
    Ok(CiApplyListView {
        v: 1,
        releases,
        held,
        status,
        refused,
        github_output,
        step_summary,
    })
}

/// Every release as a Markdown table for the step summary, then why each
/// held release is held.
fn summary(status: &[ReleaseStatusRow]) -> String {
    let mut markdown = "### Releases\n\n| project | environment | live | behind | desired | held by |\n| --- | --- | --- | --- | --- | --- |\n"
        .to_owned();
    let commit = |commit: &Option<Commit>| {
        commit
            .as_ref()
            .map_or_else(String::new, |commit| format!("`{commit}`"))
    };
    for row in status {
        let _ = writeln!(
            markdown,
            "| `{}` | `{}` | {} | {} | {} | {} |",
            row.project,
            row.environment,
            commit(&row.live),
            row.behind_text(),
            commit(&row.desired),
            row.held_by
                .as_ref()
                .map_or_else(String::new, ToString::to_string),
        );
    }
    for row in status {
        if let Some(hold) = &row.held_by {
            let reason = hold.reason().replace('\n', " ");
            let _ = write!(
                markdown,
                "\n- `{}@{}` is held by {hold}: {reason}",
                row.project, row.environment
            );
        }
    }
    markdown.push('\n');
    markdown
}

/// 3 when the request the caller serves releases nothing for a project.
impl Exits for CiApplyListView {
    fn exit_status(&self) -> ExitStatus {
        if self.refused.is_empty() {
            ExitStatus::Success
        } else {
            ExitStatus::Held
        }
    }
}
