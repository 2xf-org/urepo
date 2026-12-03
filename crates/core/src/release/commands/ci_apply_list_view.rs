//! `urepo ci apply --list`: the pending releases, as a matrix for the release
//! workflow.

use std::path::PathBuf;

use serde::Serialize;

use crate::actions;
use crate::error::{Error, Exits};
use crate::graph::Graph;
use crate::model::{EnvironmentName, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::contracts::contract_hashes::{self, ContractHashes};
use crate::release::contracts::joint_plan::JointPlanner;
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo ci apply --list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiApplyListView {
    /// The version of the view.
    pub v: u32,
    /// Each release with an instance not live on its desired commit, by
    /// project and then in chain order.
    pub releases: Vec<PendingRelease>,
    /// The file `GITHUB_OUTPUT` names, to which the line
    /// `releases=<matrix>` was appended, when the variable is set.
    pub github_output: Option<PathBuf>,
}

/// The name of the step output the release workflow reads as
/// `steps.urepo.outputs.releases`.
const OUTPUT: &str = "releases";

/// One matrix entry read by `release.yml` (`env`, `project`, `id`, the
/// concurrency `group`, and the `runner` label).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PendingRelease {
    /// The project whose release the job runs.
    pub project: ProjectName,
    /// The environment.
    #[serde(rename = "env")]
    pub environment: EnvironmentName,
    /// What `urepo ci apply` takes: the release address, `project@environment`.
    pub id: String,
    /// The concurrency group: `urepo-<environment>-<project>`, or for a project
    /// a contract binds, `urepo-<environment>-<a>+<b>` over every project bound
    /// with it, so that a joint release and a release of either partner
    /// alone never run at once.
    pub group: String,
    /// The projects the release moves: the project, and the partners of a
    /// joint release, which get no entry of their own.
    pub projects: Vec<ProjectName>,
    /// The runner label of the job that applies it, the release table's
    /// `runner`.
    pub runner: String,
}

/// The releases whose desired commit is not live on every instance, a joint
/// release as one entry.
///
/// The list says only which releases to run. Each `urepo ci apply <id>`
/// computes its desired commit, its live commits, its partners and its gates
/// again inside its concurrency group, so nothing computed here is trusted
/// later; a release held by a gate is listed too, and its run reports the
/// gate.
///
/// When `GITHUB_OUTPUT` is set, the line `releases=<json>` is appended to
/// it, the JSON being the list of releases.
///
/// # Errors
///
/// When the configuration on the main branch is wrong, GitHub, the history
/// or the store fails to answer, or the output file cannot be written.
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
    let capabilities = Reach::of(capabilities, session, graph)?;
    let main = capabilities
        .github
        .branch_head(sys, subject::main_branch(graph)?)
        .await?;
    let hashes = ContractHashes::default();
    let mut planner = JointPlanner::new(sys, graph, capabilities, &hashes, &main);
    let mut releases: Vec<PendingRelease> = Vec::new();
    for subject in Subject::all(graph) {
        let address = subject.address();
        let covered = releases.iter().any(|release| {
            release.environment == address.environment
                && release.projects.contains(&address.project)
        });
        if covered {
            continue;
        }
        let survey = planner.survey(&subject).await?.clone();
        let target = match survey.desired.commit() {
            Some(target) if survey.pending() => target.clone(),
            _ => continue,
        };
        let plan = planner.plan(subject, survey, target).await?;
        let projects = if plan.held() {
            vec![address.project.clone()]
        } else {
            plan.members
                .iter()
                .map(|member| member.subject.project.name.clone())
                .collect()
        };
        releases.push(PendingRelease {
            group: concurrency_group(graph, &address),
            id: address.to_string(),
            project: address.project,
            environment: address.environment,
            projects,
            runner: subject.table.runner.clone(),
        });
    }
    let matrix = serde_json::to_string(&releases).expect("the matrix is JSON");
    let github_output = actions::append_output(sys, OUTPUT, &matrix)?;
    Ok(CiApplyListView {
        v: 1,
        releases,
        github_output,
    })
}

impl Exits for CiApplyListView {}

/// The concurrency group of a release of `address`, which every job that
/// applies it must hold.
///
/// GitHub gives a job one group, and a joint release moves several projects,
/// so every project that contracts bind together, directly or through
/// others, shares one group per environment: `urepo-<environment>-<a>+<b>` with
/// the names sorted. A standalone project keeps `urepo-<environment>-<project>`.
/// Every release of a bound project, alone or joint, then excludes every
/// other release of its partners.
#[must_use]
pub fn concurrency_group(graph: &Graph, address: &ReleaseAddress) -> String {
    let members = contract_hashes::bound_together(graph, &address.project);
    let names: Vec<&str> = members.iter().map(|name| name.as_str()).collect();
    format!("urepo-{}-{}", address.environment, names.join("+"))
}
