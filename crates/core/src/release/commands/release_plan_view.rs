//! `urepo release plan <project@env>`: what a release would do, and the state
//! of each gate.

use std::mem;
use std::path::Path;

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, ExitStatus, Exits};
use crate::graph::Graph;
use crate::model::{Commit, EnvironmentName, InstanceName, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::release::contracts::contract_hashes::ContractHashes;
use crate::release::contracts::joint_plan::{JointPartner, JointPlanner};
use crate::release::gates::gate_report::GateReport;
use crate::release::reconciler::desired::{self, Desired};
use crate::release::reconciler::live::Live;
use crate::release::reconciler::rollout::Rollout;
use crate::release::reconciler::survey::Survey;
use crate::release::reconciler::table_commands::{self, PlanOutput};
use crate::release::release_error::ReleaseError;
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo release plan`, and the body of a release pull request.
///
/// [`ReleasePlanView::write`] writes it for people on any [`PlanFormat`](crate::release::PlanFormat).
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
    /// Each instance, with what is live on it and what `plan` printed for
    /// it when it is not live on the target.
    pub instances: Vec<InstancePlan>,
    /// The commits between the live commits and the target that change the
    /// project or a project it depends on, newest first.
    pub commits: Vec<Commit>,
    /// The projects in the environment the release leaves untouched.
    pub unaffected: Vec<ProjectName>,
    /// Verdict for each release gate evaluated against the target.
    pub gates: Vec<GateReport>,
    /// Present when the target changes a contract whose bound partner is live
    /// on a different hash, requiring a joint release.
    pub joint: Option<JointRelease>,
    /// Whether a gate holds the release; the command exits 3.
    pub held: bool,
}

/// What makes a release joint, and what it can do instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JointRelease {
    /// Each bound project live on another contract hash, the hash its release
    /// file must target, and whether it does.
    pub partners: Vec<JointPartner>,
    /// The partners that would move now, each with its target and gates.
    pub members: Vec<JointMember>,
    /// The newest commit of the project that could still be released alone:
    /// its contract hashes equal what every peer is live on.
    pub alone: Option<Commit>,
}

/// A partner that moves in a joint release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JointMember {
    /// The partner.
    pub project: ProjectName,
    /// The commit its release file targets.
    pub target: Commit,
    /// Its gates.
    pub gates: Vec<GateReport>,
}

/// One instance of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstancePlan {
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// The commit live on it.
    pub live: Option<Commit>,
    /// What the `plan` command or the extension answered, when the instance
    /// would change and the release table can tell.
    pub steps: Option<PlanOutput>,
}

/// What a release of `address` would do. The target is `commit`, or by
/// default the commit live on every instance of the preceding environment;
/// in an environment that follows none, the newest commit of the main
/// branch that changes the project and passes its checks. `instance` limits
/// the plan to one instance. With `tasks`, the tasks of the table's
/// `prepare` run in the checkout before its `plan` command; without, neither
/// runs, and no code of the target runs at all.
///
/// # Errors
///
/// When the address names no release, there is no target, the instance is
/// unknown, or GitHub, the history, the store, a task of `prepare` or a
/// command fails.
pub async fn plan(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    tasks: Option<&dyn TaskRunner>,
    address: &ReleaseAddress,
    commit: Option<&Commit>,
    instance: Option<&InstanceName>,
) -> Result<ReleasePlanView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::of(capabilities, session, graph)?;
    let subject = Subject::new(graph, address)?;
    let main = capabilities
        .github
        .branch_head(sys, subject::main_branch(graph)?)
        .await?;
    let survey = Survey::take(sys, graph, capabilities, &subject, &main).await?;
    let target = match commit {
        Some(commit) => commit.clone(),
        None => default_target(sys, graph, capabilities, &subject, &main, &survey).await?,
    };
    let chosen: Vec<(Option<InstanceName>, Live)> = survey
        .rollout
        .select(address, instance)?
        .into_iter()
        .map(|position| {
            (
                survey.rollout.instances[position].clone(),
                survey.lives[position].clone(),
            )
        })
        .collect();
    let folders = subject.folders(graph);
    let tooled = capabilities.tooled(sys, subject.project)?;
    let mut commits: Vec<Commit> = Vec::new();
    let mut instances = Vec::with_capacity(chosen.len());
    let mut checkout: Option<table_commands::Checkout> = None;
    for (name, live) in chosen {
        let steps = if live.commit.as_ref() == Some(&target) {
            None
        } else {
            let between = capabilities
                .history
                .commits(sys, live.commit.as_ref(), &target, &folders)
                .await?;
            for commit in between {
                if !commits.contains(&commit) {
                    commits.push(commit);
                }
            }
            match tasks {
                None => None,
                Some(tasks) => {
                    let root = match &checkout {
                        Some(open) => open,
                        None => {
                            let opened = table_commands::Checkout::of(
                                sys,
                                graph,
                                capabilities.history,
                                &target,
                            )
                            .await?;
                            let prepared = prepare(sys, graph, tasks, &subject, &opened.root).await;
                            if let Err(error) = prepared {
                                opened.close(sys, capabilities.history).await?;
                                return Err(error);
                            }
                            checkout.insert(opened)
                        }
                    };
                    table_commands::plan(
                        &tooled,
                        capabilities.registry,
                        &subject,
                        name.as_ref(),
                        live.commit.as_ref(),
                        &target,
                        &root.root,
                    )
                    .await?
                }
            }
        };
        instances.push(InstancePlan {
            instance: name,
            live: live.commit,
            steps,
        });
    }
    if let Some(checkout) = checkout {
        checkout.close(sys, capabilities.history).await?;
    }
    let hashes = ContractHashes::default();
    let mut planner = JointPlanner::new(sys, graph, capabilities, &hashes, &main);
    let plan = planner.plan(subject, survey, target.clone()).await?;
    let held = plan.held();
    let moving: Vec<&ProjectName> = plan
        .members
        .iter()
        .map(|member| &member.subject.project.name)
        .chain(plan.partners.iter().map(|partner| &partner.project))
        .collect();
    let unaffected = graph
        .projects()
        .filter(|other| {
            !moving.contains(&&other.name) && other.releases.contains_key(&subject.environment.name)
        })
        .map(|other| other.name.clone())
        .collect();
    let joint = if plan.partners.is_empty() {
        None
    } else {
        let alone = planner.alone(&subject, &target).await?;
        let members = plan.members[1..]
            .iter()
            .map(|member| JointMember {
                project: member.subject.project.name.clone(),
                target: member.target.clone(),
                gates: member.gates.clone(),
            })
            .collect();
        Some(JointRelease {
            partners: plan.partners.clone(),
            members,
            alone,
        })
    };
    let mut members = plan.members;
    let gates = mem::take(&mut members[0].gates);
    Ok(ReleasePlanView {
        v: 1,
        project: address.project.clone(),
        environment: address.environment.clone(),
        target,
        instances,
        commits,
        unaffected,
        gates,
        joint,
        held,
    })
}

/// Resolves the default target commit of `subject` without running `plan`
/// commands or evaluating gates.
pub(super) async fn default_target_of(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
) -> Result<Commit, Error> {
    if subject.preceding_release(graph).is_some() {
        return preceding_target(sys, graph, capabilities, subject).await;
    }
    let main = capabilities
        .github
        .branch_head(sys, subject::main_branch(graph)?)
        .await?;
    let survey = Survey::take(sys, graph, capabilities, subject, &main).await?;
    default_target(sys, graph, capabilities, subject, &main, &survey).await
}

/// The target of a plan without `--commit`.
async fn default_target(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    main: &Commit,
    survey: &Survey,
) -> Result<Commit, Error> {
    if subject.preceding_release(graph).is_some() {
        return preceding_target(sys, graph, capabilities, subject).await;
    }
    let newest = desired::automatic(sys, graph, capabilities, subject, main, &survey.lives).await?;
    match newest {
        Desired::Auto { commit } => Ok(commit),
        Desired::Requested(_) | Desired::Nothing { .. } => Err(ReleaseError::NoTarget {
            address: subject.address(),
            reason: "no commit of the project passes its checks".to_owned(),
        }
        .into()),
    }
}

/// The commit live on every instance of the preceding environment.
async fn preceding_target(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
) -> Result<Commit, Error> {
    let no_target = |reason: String| ReleaseError::NoTarget {
        address: subject.address(),
        reason,
    };
    let before = match subject.preceding_release(graph) {
        Some(Ok(before)) => before,
        Some(Err(preceding)) => {
            return Err(no_target(format!("it takes no part in {preceding}")).into());
        }
        None => {
            unreachable!("preceding_target is called only when subject has a preceding release")
        }
    };
    let preceding = &before.environment.name;
    let rollout = Rollout::of(sys, graph, capabilities.registry, &before).await?;
    let mut lives = Vec::with_capacity(rollout.instances.len());
    for instance in &rollout.instances {
        let name = before.record_name(instance.as_ref());
        lives.push(Live::read(sys, capabilities.github, &name).await?.commit);
    }
    match lives.first() {
        Some(Some(first)) if lives.iter().all(|live| live.as_ref() == Some(first)) => {
            Ok(first.clone())
        }
        _ => Err(no_target(format!(
            "no commit is live on every instance of {preceding}"
        ))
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

/// Runs the tasks of the table's `prepare` in the checkout at `root`.
async fn prepare(
    sys: &dyn Sys,
    graph: &Graph,
    tasks: &dyn TaskRunner,
    subject: &Subject<'_>,
    root: &Path,
) -> Result<(), Error> {
    let mut addresses = Vec::new();
    for reference in &subject.table.prepare {
        addresses.extend(graph.resolve(&subject.project.name, reference)?);
    }
    if addresses.is_empty() {
        return Ok(());
    }
    let ran = tasks
        .prepare(sys, root, &addresses)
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
