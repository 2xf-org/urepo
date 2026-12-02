//! `urepo release status [project]`: per project and environment, what is live,
//! what is desired, the gate that holds it, and where projects a
//! contract binds are live on different contract hashes.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, Exits};
use crate::graph::Graph;
use crate::model::Hash;
use crate::model::{
    Commit, ContractName, EnvironmentName, InstanceName, Project, ProjectName, ReleaseAddress,
};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::github::DeploymentState;
use crate::release::contracts::contract_hashes::{self, ContractHashes};
use crate::release::contracts::joint_plan::JointPlanner;
use crate::release::gates::gate_report::GateReport;
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo release status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseStatusView {
    /// The version of the view.
    pub v: u32,
    /// One row per instance of each project in each environment it takes
    /// part in, by project and then in chain order.
    pub rows: Vec<ReleaseStatusRow>,
    /// The rows of each project in each environment, in the order of
    /// `rows`, so that a project with many instances reads as one line
    /// when they all agree.
    pub groups: Vec<StatusGroup>,
    /// Each instance where two projects a contract binds are live on
    /// different contract hashes, for the selected projects and their peers.
    pub disagreements: Vec<Disagreement>,
}

/// One instance of one project in one environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseStatusRow {
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// The commit live on it.
    pub live: Option<Commit>,
    /// The state of its most recent deployment record.
    pub latest: Option<DeploymentState>,
    /// The commit desired for it.
    pub desired: Option<Commit>,
    /// The first gate that holds it, when it is not live on the desired
    /// commit and a gate holds the release.
    pub held_by: Option<GateReport>,
    /// The contract hash of the live commit, for each contract that binds
    /// the project.
    pub contracts: Vec<LiveContract>,
}

/// The consecutive rows of one project in one environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StatusGroup {
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The position in `rows` of the group's first row.
    pub first: usize,
    /// How many rows the group has, one per instance.
    pub instances: usize,
    /// Whether every instance has the same live and desired commit and no
    /// gate holds any of them, so that one line with the count says all a
    /// person needs; `rows` keeps each instance.
    pub uniform: bool,
}

/// The contract hash of a live commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LiveContract {
    /// The contract.
    pub contract: ContractName,
    /// The hash of its files at the live commit.
    pub hash: Hash,
}

/// Two projects a contract binds, live on different hashes in one instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Disagreement {
    /// The contract.
    pub contract: ContractName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// Each of the two projects with its live commit, hash and latest record.
    pub projects: Vec<DisagreeingProject>,
    /// What holds and what ends it.
    pub reason: String,
}

/// One side of a disagreement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DisagreeingProject {
    /// The project.
    pub project: ProjectName,
    /// Its live commit.
    pub live: Commit,
    /// The contract hash of that commit.
    pub hash: Hash,
    /// The state of its most recent deployment record there.
    pub latest: Option<DeploymentState>,
}

/// The status of every release of `projects`.
///
/// # Errors
///
/// When the configuration on the main branch is wrong, or GitHub, the
/// history or the store fails to answer.
pub async fn status(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    projects: &[&Project],
) -> Result<ReleaseStatusView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::new(capabilities, session.registry()?);
    let main = capabilities
        .github
        .branch_head(sys, subject::main_branch(graph)?)
        .await?;
    let hashes = ContractHashes::default();
    let mut planner = JointPlanner::new(sys, graph, capabilities, &hashes, &main);
    let mut rows = Vec::new();
    for project in projects {
        for subject in Subject::of_project(graph, project) {
            let survey = planner.survey(&subject).await?.clone();
            let desired = survey.desired.commit().cloned();
            let pending = survey.pending();
            let lives = survey.lives.clone();
            let instances = survey.rollout.instances.clone();
            let held_by = match desired.clone() {
                Some(target) if pending => {
                    let plan = planner.plan(subject, survey, target).await?;
                    plan.members
                        .iter()
                        .flat_map(|member| member.gates.iter())
                        .find(|gate| gate.holds())
                        .cloned()
                }
                _ => None,
            };
            for (instance, live) in instances.iter().zip(&lives) {
                let mut contracts = Vec::new();
                if let Some(commit) = &live.commit {
                    for contract in contract_hashes::binding(graph, &project.name) {
                        let hash = hashes.hash(sys, capabilities, contract, commit).await?;
                        contracts.push(LiveContract {
                            contract: contract.name.clone(),
                            hash,
                        });
                    }
                }
                let waiting = live.commit != desired;
                rows.push(ReleaseStatusRow {
                    project: project.name.clone(),
                    environment: subject.environment.name.clone(),
                    instance: instance.clone(),
                    live: live.commit.clone(),
                    latest: live.latest,
                    desired: desired.clone(),
                    held_by: held_by.clone().filter(|_| waiting),
                    contracts,
                });
            }
        }
    }
    let disagreements =
        disagreements(sys, graph, capabilities, &hashes, &mut planner, projects).await?;
    Ok(ReleaseStatusView {
        v: 1,
        groups: groups(&rows),
        rows,
        disagreements,
    })
}

/// The groups of `rows`: each run of rows of one project in one
/// environment.
fn groups(rows: &[ReleaseStatusRow]) -> Vec<StatusGroup> {
    let mut groups: Vec<StatusGroup> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(group) = groups.last_mut()
            && group.project == row.project
            && group.environment == row.environment
        {
            let first = &rows[group.first];
            group.instances += 1;
            group.uniform &= row.live == first.live && row.desired == first.desired;
            group.uniform &= row.held_by.is_none();
            continue;
        }
        groups.push(StatusGroup {
            project: row.project.clone(),
            environment: row.environment.clone(),
            first: index,
            instances: 1,
            uniform: row.held_by.is_none(),
        });
    }
    groups
}

/// What one project has live on one instance.
struct Side {
    project: ProjectName,
    live: Commit,
    latest: Option<DeploymentState>,
}

/// Every instance where two projects bound by a contract that binds one of
/// `projects` are live on different hashes, unless the contract's check
/// declared the pair compatible.
async fn disagreements(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    hashes: &ContractHashes,
    planner: &mut JointPlanner<'_, '_>,
    projects: &[&Project],
) -> Result<Vec<Disagreement>, Error> {
    let selected: BTreeSet<&ProjectName> = projects.iter().map(|project| &project.name).collect();
    let mut found = Vec::new();
    for contract in graph.workspace().contracts.values() {
        if !contract.binds.iter().any(|bound| selected.contains(bound)) {
            continue;
        }
        for environment in &graph.workspace().environments {
            let mut sides: BTreeMap<Option<InstanceName>, Vec<Side>> = BTreeMap::new();
            for bound in &contract.binds {
                let address = ReleaseAddress {
                    project: bound.clone(),
                    environment: environment.name.clone(),
                };
                let Ok(subject) = Subject::new(graph, &address) else {
                    continue;
                };
                let survey = planner.survey(&subject).await?;
                for (instance, live) in survey.rollout.instances.iter().zip(&survey.lives) {
                    if let Some(commit) = &live.commit {
                        sides.entry(instance.clone()).or_default().push(Side {
                            project: bound.clone(),
                            live: commit.clone(),
                            latest: live.latest,
                        });
                    }
                }
            }
            for (instance, sides) in sides {
                for (index, first) in sides.iter().enumerate() {
                    for second in &sides[index + 1..] {
                        let first_hash = hashes
                            .hash(sys, capabilities, contract, &first.live)
                            .await?;
                        let second_hash = hashes
                            .hash(sys, capabilities, contract, &second.live)
                            .await?;
                        if first_hash == second_hash {
                            continue;
                        }
                        if let Some(check) = &contract.check {
                            let trusted = capabilities.trusted;
                            if trusted
                                .compatible(sys, check, &first.live, &second.live)
                                .await?
                                || trusted
                                    .compatible(sys, check, &second.live, &first.live)
                                    .await?
                            {
                                continue;
                            }
                        }
                        let failed = [first, second]
                            .into_iter()
                            .find(|side| side.latest == Some(DeploymentState::Failure));
                        let reason = match failed {
                            Some(failed) => format!(
                                "the latest release of {} failed here; the gate contract holds \
                                 the next release of {} and {} until {} is released again or \
                                 its release file is moved",
                                failed.project, first.project, second.project, failed.project
                            ),
                            None => format!(
                                "the gate contract holds the next release of {} or {} until \
                                 both are on one hash",
                                first.project, second.project
                            ),
                        };
                        found.push(Disagreement {
                            contract: contract.name.clone(),
                            environment: environment.name.clone(),
                            instance: instance.clone(),
                            projects: vec![
                                DisagreeingProject {
                                    project: first.project.clone(),
                                    live: first.live.clone(),
                                    hash: first_hash,
                                    latest: first.latest,
                                },
                                DisagreeingProject {
                                    project: second.project.clone(),
                                    live: second.live.clone(),
                                    hash: second_hash,
                                    latest: second.latest,
                                },
                            ],
                            reason,
                        });
                    }
                }
            }
        }
    }
    Ok(found)
}

impl Exits for ReleaseStatusView {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Gate;
    use crate::release::gates::gate_report::GateState;

    fn row(environment: &str, instance: &str, live: &str) -> ReleaseStatusRow {
        ReleaseStatusRow {
            project: "portal".parse().unwrap(),
            environment: environment.parse().unwrap(),
            instance: Some(instance.parse().unwrap()),
            live: Some(live.parse().unwrap()),
            latest: Some(DeploymentState::Success),
            desired: Some("9f2b7c10".parse().unwrap()),
            held_by: None,
            contracts: Vec::new(),
        }
    }

    #[test]
    fn instances_that_agree_form_one_uniform_group_and_keep_their_rows() {
        let mut rows: Vec<ReleaseStatusRow> = (0..19)
            .map(|number| row("prod", &format!("tenant{number}"), "9f2b7c10"))
            .collect();
        rows.push(row("staging", "eu", "9f2b7c10"));
        rows.push(row("staging", "us", "7c1e0d4a"));
        let groups = groups(&rows);
        let summary: Vec<(&str, usize, usize, bool)> = groups
            .iter()
            .map(|group| {
                (
                    group.environment.as_str(),
                    group.first,
                    group.instances,
                    group.uniform,
                )
            })
            .collect();
        assert_eq!(summary, [("prod", 0, 19, true), ("staging", 19, 2, false)]);
    }

    #[test]
    fn a_gate_that_holds_an_instance_breaks_the_group() {
        let mut held = row("prod", "b", "7c1e0d4a");
        held.held_by = Some(GateReport {
            gate: Gate::Approvals,
            state: GateState::Held,
            reason: "0 of 1 approvals".to_owned(),
        });
        let rows = vec![row("prod", "a", "7c1e0d4a"), held];
        assert!(!groups(&rows)[0].uniform);
    }
}
