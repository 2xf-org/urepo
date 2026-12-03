//! The stateless eight-step release reconciler for one project in one
//! environment, across every rollout wave and bracketed by `before` and
//! `finally` tasks.
//!
//! It holds no state between runs. Each run reads the release file, the
//! deployment records and the trusted records afresh, so a release that
//! stopped halfway is continued by the next run, which finds some instances
//! live and applies only the others.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_sys::{Overlay, Sys};

use crate::error::Error;
use crate::graph::Graph;
use crate::model::DryRun;
use crate::model::{Commit, Gate, ImageName, ReleaseAddress, TaskAddress, TaskReference};
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::github::{DeploymentId, DeploymentState};
use crate::release::capabilities::task_runner::{TaskRunner, TasksOutcome};
use crate::release::commands::ci_apply_view::{
    InstanceOutcome, InstanceReport, ReleaseOutcome, ReleaseReport,
};
use crate::release::contracts::contract_hashes::ContractHashes;
use crate::release::contracts::joint_plan::JointPlanner;
use crate::release::gates::gate_report::{GateReport, GateState};
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::rollout::Rollout;
use crate::release::reconciler::survey::Survey;
use crate::release::reconciler::table_commands::{self, Applied, Checkout, Placeholders};
use crate::release::release_error::ReleaseError;
use crate::release::subject::{self, Subject};

/// Runs the reconciler for `subject`: steps 1 to 3 always, and steps 5 to 8
/// unless `dry_run` is on. Step 4, the concurrency group, is the release
/// workflow's: the caller already holds the group of every project the
/// release can move (`commands::ci_apply_list_view::concurrency_group`).
///
/// A joint release moves the bound partners with `subject`: each partner's
/// gates must pass too, the records of every member are created before any
/// task, each member's `prepare` tasks run in its checkout, then the
/// `before` tasks of all of them, then each member's waves in turn, and the
/// `finally` tasks of all of them last.
///
/// `finally` runs whenever `before` started. When the tasks of `before`
/// cannot be run at all (a configuration error, a store that does not
/// answer), every record this run created is set to *failure*, `finally`
/// runs, and the run ends with [`ReleaseError::Tasks`], which exits 2 or 4
/// as its cause does, rather than reporting a failed release.
pub(crate) async fn reconcile(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    tasks: &dyn TaskRunner,
    subject: &Subject<'_>,
    dry_run: DryRun,
) -> Result<ReleaseReport, Error> {
    let main = capabilities
        .github
        .branch_head(sys, subject::main_branch(graph)?)
        .await?;
    let survey = Survey::take(sys, graph, capabilities, subject, &main).await?;
    let mut lead = report_of(subject, &survey);
    let target = match &survey.desired {
        Desired::Nothing { reason } => {
            lead.outcome = ReleaseOutcome::Nothing;
            lead.reason = Some(reason.clone());
            return Ok(lead);
        }
        Desired::Requested(requested) => requested.record.commit.clone(),
        Desired::Auto { commit } => commit.clone(),
    };
    if drifted(sys, graph, capabilities, subject, &mut lead).await? {
        return Ok(lead);
    }
    if pending(&lead, &target).is_empty() {
        return Ok(lead);
    }

    let hashes = ContractHashes::default();
    let mut planner = JointPlanner::new(sys, graph, capabilities, &hashes, &main);
    let plan = planner.plan(*subject, survey, target).await?;
    let mut reports = vec![lead];
    for member in &plan.members[1..] {
        let mut report = report_of(&member.subject, &member.survey);
        if drifted(sys, graph, capabilities, &member.subject, &mut report).await? {
            reports[0].outcome = ReleaseOutcome::Drift;
            reports[0].reason = Some(format!(
                "{} moves with this release, and its platform reports another live commit \
                 than its records",
                member.subject.project.name
            ));
            reports.push(report);
            return Ok(assemble(reports));
        }
        reports.push(report);
    }
    let mut images = Vec::with_capacity(plan.members.len());
    for (member, report) in plan.members.iter().zip(&mut reports) {
        report.gates.clone_from(&member.gates);
        let names = table_commands::images_named(&member.subject);
        match table_commands::digests(sys, capabilities, &member.subject, &names, &member.target)
            .await?
        {
            Ok(digests) => images.push(digests),
            Err(reason) => {
                hold_checks(&mut report.gates, reason);
                images.push(BTreeMap::new());
            }
        }
    }
    let held = reports
        .iter()
        .any(|report| report.gates.iter().any(GateReport::holds));
    if held || dry_run == DryRun::On {
        let (outcome, instance) = if held {
            (ReleaseOutcome::Held, InstanceOutcome::Held)
        } else {
            (ReleaseOutcome::WouldApply, InstanceOutcome::WouldApply)
        };
        for (member, report) in plan.members.iter().zip(&mut reports) {
            report.outcome = outcome;
            for index in pending(report, &member.target) {
                report.instances[index].outcome = instance.clone();
            }
        }
        return Ok(assemble(reports));
    }
    let context = release_context(sys, &reports[0], subject, &plan.members[0].target);
    let mut prepares = Vec::with_capacity(plan.members.len());
    let mut before = Vec::new();
    let mut finally = Vec::new();
    for member in &plan.members {
        prepares.push(addresses(
            graph,
            &member.subject,
            &member.subject.table.prepare,
        )?);
        before.extend(addresses(
            graph,
            &member.subject,
            &member.subject.table.before,
        )?);
        finally.extend(addresses(
            graph,
            &member.subject,
            &member.subject.table.finally,
        )?);
    }

    let tooled: Vec<Overlay<'_>> = plan
        .members
        .iter()
        .map(|member| capabilities.tooled(sys, member.subject.project))
        .collect::<Result<_, Error>>()?;
    let mut records: Vec<Vec<Option<DeploymentId>>> = Vec::with_capacity(reports.len());
    for (member, report) in plan.members.iter().zip(&reports) {
        let mut ids = vec![None; report.instances.len()];
        for index in pending(report, &member.target) {
            let name = member
                .subject
                .record_name(report.instances[index].instance.as_ref());
            let id = capabilities
                .github
                .create_deployment_record(sys, &name, &member.target)
                .await?;
            ids[index] = Some(id);
        }
        records.push(ids);
    }

    // Each member's waves run in a checkout of its target commit, so what they deploy is that
    // commit's files.
    let mut checkouts = Vec::with_capacity(plan.members.len());
    for member in &plan.members {
        checkouts.push(Checkout::of(sys, graph, capabilities.history, &member.target).await?);
    }
    let runs: Vec<Run<'_>> = plan
        .members
        .iter()
        .zip(&images)
        .zip(&checkouts)
        .zip(&tooled)
        .map(|(((member, images), checkout), tooled)| Run {
            sys,
            tooled,
            capabilities,
            subject: &member.subject,
            target: &member.target,
            images,
            root: &checkout.root,
        })
        .collect();
    let address = subject.address();
    let bracketed = async {
        let mut outcome = ReleaseOutcome::Applied;
        // Each member's `prepare` runs in its own checkout, then the `before` of all of them.
        for (index, prepare) in prepares.iter().enumerate() {
            if prepare.is_empty() {
                continue;
            }
            let prepared = match tasks.prepare(&context, runs[index].root, prepare).await {
                Ok(prepared) => prepared,
                Err(error) => {
                    close_all(&runs, &records, &mut reports).await?;
                    return Err(tasks_error(&address, error).into());
                }
            };
            let failed = matches!(prepared, TasksOutcome::Failed { .. });
            reports[index].prepare = Some(prepared);
            if failed {
                outcome = ReleaseOutcome::Failed;
                reports[index].reason = Some("a task of `prepare` failed".to_owned());
                break;
            }
        }
        if outcome == ReleaseOutcome::Applied {
            let started = match tasks.run(&context, &before).await {
                Ok(started) => started,
                Err(error) => {
                    // Nothing was applied, so no record may stay in progress; the
                    // error, not a failed release, is what the run reports.
                    close_all(&runs, &records, &mut reports).await?;
                    return Err(tasks_error(&address, error).into());
                }
            };
            let failed = matches!(started, TasksOutcome::Failed { .. });
            reports[0].before = Some(started);
            if failed {
                outcome = ReleaseOutcome::Failed;
                reports[0].reason = Some("a task of `before` failed".to_owned());
            }
        }
        for ((run, member), (ids, report)) in runs
            .iter()
            .zip(&plan.members)
            .zip(records.iter().zip(reports.iter_mut()))
        {
            if outcome == ReleaseOutcome::Applied {
                outcome = run
                    .waves(&member.survey.rollout, ids, &mut report.instances)
                    .await?;
            }
        }
        for ((run, ids), report) in runs.iter().zip(&records).zip(reports.iter_mut()) {
            run.close(ids, &mut report.instances).await?;
            report.outcome = outcome;
        }
        Ok::<(), Error>(())
    };
    let result: Result<(), Error> = bracketed.await;
    let finished = tasks.run(&context, &finally).await;
    drop(runs);
    for checkout in checkouts {
        checkout.close(sys, capabilities.history).await?;
    }
    result?;
    reports[0].finally = Some(finished.map_err(|error| tasks_error(&address, error))?);
    Ok(assemble(reports))
}

/// `sys` with the variables that tell the `before` and `finally` tasks of
/// the release of `subject` to `target` which release runs them, which a task
/// reads through `pass`: `UREPO_RELEASE_FROM` is the commit live on every
/// instance the release moves, and empty when none is or they differ. In a
/// joint release, the tasks of every member see the lead's values.
fn release_context<'sys>(
    sys: &'sys dyn Sys,
    report: &ReleaseReport,
    subject: &Subject<'_>,
    target: &Commit,
) -> Overlay<'sys> {
    let mut lives = pending(report, target)
        .into_iter()
        .map(|index| report.instances[index].live.as_ref());
    let first = lives.next().flatten();
    let from = if lives.all(|live| live == first) {
        first.map(ToString::to_string).unwrap_or_default()
    } else {
        String::new()
    };
    Overlay::new(sys)
        .with_variable(ReleaseAddress::PROJECT, subject.project.name.to_string())
        .with_variable(
            ReleaseAddress::ENVIRONMENT,
            subject.environment.name.to_string(),
        )
        .with_variable(ReleaseAddress::COMMIT, target.to_string())
        .with_variable(ReleaseAddress::FROM, from)
}

/// The error of tasks of `address` that could not be run, with the exit
/// status of what stopped them.
/// Closes the records of every run, as *failure* where an instance was
/// pending, when the tasks around the release cannot run at all.
async fn close_all(
    runs: &[Run<'_>],
    records: &[Vec<Option<DeploymentId>>],
    reports: &mut [ReleaseReport],
) -> Result<(), Error> {
    for ((run, ids), report) in runs.iter().zip(records).zip(reports.iter_mut()) {
        run.close(ids, &mut report.instances).await?;
    }
    Ok(())
}

fn tasks_error(address: &ReleaseAddress, error: Error) -> ReleaseError {
    ReleaseError::Tasks {
        address: address.clone(),
        source: Box::new(error),
    }
}

/// The report of `subject` before the run does anything: every instance
/// as live as the records say.
fn report_of(subject: &Subject<'_>, survey: &Survey) -> ReleaseReport {
    ReleaseReport {
        project: subject.project.name.clone(),
        environment: subject.environment.name.clone(),
        desired: survey.desired.commit().cloned(),
        outcome: ReleaseOutcome::Live,
        reason: None,
        gates: Vec::new(),
        instances: survey
            .rollout
            .instances
            .iter()
            .zip(&survey.lives)
            .map(|(instance, live)| InstanceReport {
                instance: instance.clone(),
                live: live.commit.clone(),
                outcome: InstanceOutcome::Live,
            })
            .collect(),
        prepare: None,
        before: None,
        finally: None,
        partners: Vec::new(),
    }
}

/// The lead's report with the partners' reports inside it.
fn assemble(mut reports: Vec<ReleaseReport>) -> ReleaseReport {
    let partners = reports.split_off(1);
    let mut lead = reports.pop().expect("a release has a lead");
    lead.partners = partners;
    lead
}

/// The positions of the instances not live on `target`.
fn pending(report: &ReleaseReport, target: &Commit) -> Vec<usize> {
    report
        .instances
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.live.as_ref() != Some(target))
        .map(|(index, _)| index)
        .collect()
}

/// Asks `current` of every instance of `subject`, marks those whose answer
/// disagrees with the records, and says whether any did.
async fn drifted(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    report: &mut ReleaseReport,
) -> Result<bool, Error> {
    let tooled = capabilities.tooled(sys, subject.project)?;
    let mut drift = false;
    for entry in &mut report.instances {
        let current = table_commands::current(
            &tooled,
            graph,
            capabilities.registry,
            subject,
            entry.instance.as_ref(),
        )
        .await?;
        if let Some(current) = current
            && current != entry.live
        {
            entry.outcome = InstanceOutcome::Drift { current };
            drift = true;
        }
    }
    if drift {
        report.outcome = ReleaseOutcome::Drift;
        report.reason =
            Some("the platform reports another live commit than the deployment records".to_owned());
    }
    Ok(drift)
}

/// What every instance of one run shares.
struct Run<'call> {
    sys: &'call dyn Sys,
    /// `sys` with the tools of the project first on the `PATH`.
    tooled: &'call dyn Sys,
    capabilities: Reach<'call>,
    subject: &'call Subject<'call>,
    target: &'call Commit,
    images: &'call BTreeMap<ImageName, String>,
    /// The workspace root of the checkout of `target`.
    root: &'call Path,
}

impl Run<'_> {
    /// Step 7: each wave in order, each pending instance of it one after
    /// another. A failure ends the release, and no later instance starts.
    async fn waves(
        &self,
        rollout: &Rollout,
        records: &[Option<DeploymentId>],
        instances: &mut [InstanceReport],
    ) -> Result<ReleaseOutcome, Error> {
        let mut index = 0;
        for wave in &rollout.waves {
            for _ in wave {
                let position = index;
                index += 1;
                let Some(record) = records[position] else {
                    continue;
                };
                let entry = &mut instances[position];
                let placeholders = Placeholders {
                    subject: self.subject,
                    instance: entry.instance.as_ref(),
                    commit: Some(self.target),
                    from: entry.live.as_ref(),
                    images: self.images,
                };
                let applied = table_commands::apply(
                    self.tooled,
                    self.capabilities.registry,
                    &placeholders,
                    self.root,
                )
                .await?;
                let (state, outcome) = match applied {
                    Applied::Succeeded => (DeploymentState::Success, InstanceOutcome::Applied),
                    Applied::Failed(output) => {
                        (DeploymentState::Failure, InstanceOutcome::Failed { output })
                    }
                };
                self.capabilities
                    .github
                    .set_deployment_state(self.sys, record, state)
                    .await?;
                entry.outcome = outcome;
                if state == DeploymentState::Failure {
                    return Ok(ReleaseOutcome::Failed);
                }
            }
        }
        Ok(ReleaseOutcome::Applied)
    }

    /// Sets the record of every instance the release did not reach to
    /// *failure*, so no record stays *in progress* after a run that ended.
    async fn close(
        &self,
        records: &[Option<DeploymentId>],
        instances: &mut [InstanceReport],
    ) -> Result<(), Error> {
        for (record, entry) in records.iter().zip(instances) {
            let Some(record) = record else {
                continue;
            };
            if matches!(
                entry.outcome,
                InstanceOutcome::Applied | InstanceOutcome::Failed { .. }
            ) {
                continue;
            }
            self.capabilities
                .github
                .set_deployment_state(self.sys, *record, DeploymentState::Failure)
                .await?;
            entry.outcome = InstanceOutcome::NotStarted;
        }
        Ok(())
    }
}

/// The task addresses `references` name for the project of `subject`.
fn addresses(
    graph: &Graph,
    subject: &Subject<'_>,
    references: &[TaskReference],
) -> Result<Vec<TaskAddress>, Error> {
    let mut addresses = Vec::new();
    for reference in references {
        addresses.extend(graph.resolve(&subject.project.name, reference)?);
    }
    Ok(addresses)
}

/// Holds the gate *checks* for `reason`: an image the release names has no
/// trusted digest, so it was not built by a job on the main branch.
fn hold_checks(gates: &mut [GateReport], reason: String) {
    let checks = gates
        .iter_mut()
        .find(|report| report.gate == Gate::Checks)
        .expect("the gates include checks");
    checks.state = GateState::Held;
    checks.reason = reason;
}
