//! `urepo ci apply --list`: the releases to apply now, as a matrix for the
//! release workflow, and the releases a gate or a failed attempt holds.

use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Serialize;

use crate::actions;
use crate::error::{Error, Exits};
use crate::model::{Commit, EnvironmentName, ProjectName};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::reconciler::gates;
use crate::release::reconciler::hold::{self, Hold};
use crate::release::reconciler::survey::{self, Survey};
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
    /// The file `GITHUB_OUTPUT` names, to which the line
    /// `releases=<matrix>` was appended, when the variable is set.
    pub github_output: Option<PathBuf>,
    /// The file `GITHUB_STEP_SUMMARY` names, to which the held releases were
    /// appended, when the variable is set and a release is held.
    pub step_summary: Option<PathBuf>,
}

/// The name of the step output the release workflow reads as
/// `steps.urepo.outputs.releases`.
const OUTPUT: &str = "releases";

/// One matrix entry the release workflow reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PendingRelease {
    /// The project.
    pub project: ProjectName,
    /// The environment, which names the job's GitHub environment.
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
/// gates pass now and those a gate or a failed attempt holds.
///
/// The list says only which releases to run. Each `urepo ci apply <id>`
/// computes its desired commit, its live commit and its gates again inside
/// its concurrency group, so nothing computed here is trusted later.
///
/// When `GITHUB_OUTPUT` is set, the line `releases=<json>` is appended to
/// it, the JSON being the list of releases to apply. When
/// `GITHUB_STEP_SUMMARY` is set and a release is held, a table of the held
/// releases and what holds each is appended to it.
///
/// # Errors
///
/// When GitHub, the history or the store fails to answer, or an output file
/// cannot be written.
///
/// # Panics
///
/// Never: the matrix is names and strings, which is JSON.
pub async fn ci_apply_list(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
) -> Result<CiApplyListView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let main = survey::main_head(sys, graph, reach).await?;
    let mut releases = Vec::new();
    let mut held = Vec::new();
    for subject in Subject::all(graph) {
        let survey = Survey::take(sys, graph, reach, &subject, &main).await?;
        let Some(target) = survey.pending() else {
            continue;
        };
        let gated = gates::evaluate(sys, graph, reach, &subject, &survey.desired, target).await?;
        let hold = hold::held_by(sys, reach, &subject, &survey.desired, target, &gated).await?;
        let address = subject.address();
        match hold {
            Some(hold) => held.push(HeldRelease {
                project: address.project,
                environment: address.environment,
                desired: target.clone(),
                held_by: hold,
            }),
            None => releases.push(PendingRelease {
                group: format!("urepo-{}-{}", address.environment, address.project),
                id: address.to_string(),
                project: address.project,
                environment: address.environment,
                runner: subject.table.runner.clone(),
            }),
        }
    }
    let matrix = serde_json::to_string(&releases).expect("the matrix is JSON");
    let github_output = actions::append_output(sys, OUTPUT, &matrix)?;
    let step_summary = if held.is_empty() {
        None
    } else {
        actions::append_summary(sys, &summary(&held))?
    };
    Ok(CiApplyListView {
        v: 1,
        releases,
        held,
        github_output,
        step_summary,
    })
}

/// The held releases as a Markdown table for the step summary.
fn summary(held: &[HeldRelease]) -> String {
    let mut markdown =
        "### Held releases\n\n| release | desired | held by | reason |\n| --- | --- | --- | --- |\n"
            .to_owned();
    for release in held {
        let reason = release
            .held_by
            .reason()
            .replace('|', "\\|")
            .replace('\n', " ");
        let _ = writeln!(
            markdown,
            "| `{}@{}` | `{}` | {} | {reason} |",
            release.project, release.environment, release.desired, release.held_by
        );
    }
    markdown
}

impl Exits for CiApplyListView {}
