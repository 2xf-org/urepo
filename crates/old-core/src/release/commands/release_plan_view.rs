//! `urepo release plan <project@env>`: what a release would do, and the state
//! of each gate.

use serde::Serialize;
use urepo_sys::{Overlay, Sys};

use crate::error::{Error, ExitStatus, Exits};
use crate::graph::Graph;
use crate::model::{Commit, EnvironmentName, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{self, Capabilities, Reach};
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::release::reconciler::desired::{self, Desired};
use crate::release::reconciler::gates::{self, GateReport};
use crate::release::reconciler::reconciler;
use crate::release::reconciler::survey::{self, Survey};
use crate::release::reconciler::table_commands::{self, Checkout, PlanOutput};
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;
use crate::session::Session;

/// The view of `urepo release plan`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleasePlanView {
    /// The version of the view.
    pub v: u32,
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The commit the release would make live.
    pub target: Commit,
    /// The commit live now.
    pub live: Option<Commit>,
    /// What the `plan` command or the extension answered, when the target
    /// is not live and the release table can tell.
    pub steps: Option<PlanOutput>,
    /// The commits between the live commit and the target that change the
    /// project or a project it depends on, newest first.
    pub commits: Vec<Commit>,
    /// Each gate at the target.
    pub gates: Vec<GateReport>,
    /// Whether a gate holds the release; the command exits 3.
    pub held: bool,
}

/// What a release of `address` would do. The target is `commit`, or by
/// default the commit live in the preceding environment; in an environment
/// that follows none, the newest commit of the main branch that changes the
/// project and passes its checks. When the target is not live, the tasks of
/// the table's `prepare` run in a checkout of it, then its `plan` command.
///
/// # Errors
///
/// When the address names no release, there is no target, or the forge, the
/// history, the store, a task of `prepare` or a command fails.
pub async fn plan(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    tasks: &dyn TaskRunner,
    address: &ReleaseAddress,
    commit: Option<&Commit>,
) -> Result<ReleasePlanView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let subject = Subject::new(graph, address)?;
    let main = survey::main_head(sys, graph, reach).await?;
    let survey = Survey::take(sys, graph, reach, &subject, &main).await?;
    let target = match commit {
        Some(commit) => commit.clone(),
        None => default_target(sys, graph, reach, &subject, &main, survey.live.as_ref()).await?,
    };
    let gated = gates::evaluate(sys, graph, reach, &subject, &target).await?;
    let mut commits = Vec::new();
    let mut steps = None;
    if survey.live.as_ref() != Some(&target) {
        commits = reach
            .history
            .commits(sys, survey.live.as_ref(), &target, &subject.folders(graph))
            .await?;
        let checkout = Checkout::of(sys, graph, reach.history, &target).await?;
        let planned = async {
            prepare(sys, graph, reach, tasks, &subject, &checkout).await?;
            let tooled = reach.tooled(sys, subject.project).await?;
            table_commands::plan(
                &tooled,
                reach.registry,
                &subject,
                survey.live.as_ref(),
                &target,
                &checkout.root,
            )
            .await
        }
        .await;
        checkout.close(sys, reach.history).await?;
        steps = planned?;
    }
    Ok(ReleasePlanView {
        v: 1,
        project: address.project.clone(),
        environment: address.environment.clone(),
        held: gated.held_by().is_some(),
        target,
        live: survey.live,
        steps,
        commits,
        gates: gated.gates,
    })
}

/// The target of a release that names no commit: the commit live in the
/// preceding environment, or, in an environment that follows none, the
/// newest commit of the main branch up to `main` that changes the project and
/// passes its checks.
pub(super) async fn default_target(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    main: &Commit,
    live: Option<&Commit>,
) -> Result<Commit, Error> {
    let no_target = |reason: String| ReleaseError::NoTarget {
        address: subject.address(),
        reason,
    };
    match subject.preceding_release(graph) {
        Some(Ok(before)) => reach
            .forge
            .live_commit(sys, &before.environment.name, &before.project.name)
            .await?
            .ok_or_else(|| {
                no_target(format!(
                    "nothing is live in {preceding}: release {project}@{preceding} first \
                     (urepo release request {project}@{preceding})",
                    project = before.project.name,
                    preceding = before.environment.name
                ))
                .into()
            }),
        Some(Err(preceding)) => Err(no_target(format!("it takes no part in {preceding}")).into()),
        None => match desired::automatic(sys, graph, reach, subject, main, live).await? {
            Desired::Auto { commit } => Ok(commit),
            Desired::Requested { .. } | Desired::Nothing { .. } => {
                Err(no_target("no commit of the project passes its checks".to_owned()).into())
            }
        },
    }
}

/// Runs the tasks of the table's `prepare` in `checkout`, without the
/// credentials of the forge.
async fn prepare(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    tasks: &dyn TaskRunner,
    subject: &Subject<'_>,
    checkout: &Checkout,
) -> Result<(), Error> {
    let addresses = reconciler::addresses(graph, subject)?;
    if addresses.is_empty() {
        return Ok(());
    }
    let tokenless = capabilities::without_credentials(reach.forge, Overlay::new(sys));
    let ran = tasks
        .run(&tokenless, &checkout.root, &addresses)
        .await
        .map_err(|error| ReleaseError::Tasks {
            address: subject.address(),
            source: Box::new(error),
        })?;
    match ran {
        TasksOutcome::Succeeded => Ok(()),
        TasksOutcome::Failed { output } => Err(ReleaseError::Prepare {
            address: subject.address(),
            output,
        }
        .into()),
    }
}

/// 3 when a gate holds the release.
impl Exits for ReleasePlanView {
    fn exit_status(&self) -> ExitStatus {
        if self.held {
            ExitStatus::Held
        } else {
            ExitStatus::Success
        }
    }
}
