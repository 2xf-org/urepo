//! Which projects a release moves: the project alone, or with the bound
//! projects whose contract it changes, as a joint release.
//!
//! The gate *contract* of a release passes when the target's contract hash
//! equals the hash of the commit live for every other bound project in every
//! instance, or a `check` task declared the pair compatible. Otherwise the
//! release is joint: it waits until the newest request of each such peer
//! targets a commit with the same contract hash, as one request that names
//! the peers with `--with` makes them, and then the reconciler
//! applies all of them under the gates of all of them, inside the `before`
//! and `finally` tasks of all of them.
//!
//! A limit of the protocol: a joint release that fails on one project
//! leaves the projects on different contract hashes. The failure record shows
//! it, and the gate *contract* holds the next release of either until the
//! failed one is released again or a new request moves it. `urepo release
//! status` lists the disagreement; nothing repairs it on its own.

use std::collections::BTreeMap;

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::Hash;
use crate::model::{Commit, Contract, ContractName, Gate, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::Reach;
use crate::release::contracts::contract_hashes::{self, ContractHashes, Mismatch};
use crate::release::gates::gate_report::{self, GateReport, GateState};
use crate::release::reconciler::survey::Survey;
use crate::release::subject::Subject;

/// One project a release moves.
pub(crate) struct Member<'graph> {
    /// The project in the environment.
    pub(crate) subject: Subject<'graph>,
    /// Its instances, what is live on them, and what is desired.
    pub(crate) survey: Survey,
    /// The commit it moves to.
    pub(crate) target: Commit,
    /// Its five gates, *contract* last.
    pub(crate) gates: Vec<GateReport>,
}

/// The projects a release moves, the lead first, and every peer a contract
/// asked to move with it.
pub(crate) struct JointPlan<'graph> {
    /// The lead and the partners that can move now.
    pub(crate) members: Vec<Member<'graph>>,
    /// Every peer whose live commit disagrees with a member's target.
    pub(crate) partners: Vec<JointPartner>,
}

impl JointPlan<'_> {
    /// Whether any gate of any member holds the release.
    pub(crate) fn held(&self) -> bool {
        self.members
            .iter()
            .any(|member| member.gates.iter().any(GateReport::holds))
    }
}

/// A peer that must move with a release because their contract hashes
/// differ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JointPartner {
    /// The peer.
    pub project: ProjectName,
    /// The contract.
    pub contract: ContractName,
    /// The contract hash its request must target.
    pub needs: Hash,
    /// The commit its newest request targets now, if any.
    pub desired: Option<Commit>,
    /// Whether that commit has the needed hash, so both can move now.
    pub ready: bool,
}

/// Shared context and cached release surveys for planning joint releases and
/// checking contract disagreements against one head of the main branch.
pub(crate) struct JointPlanner<'call, 'graph> {
    sys: &'call dyn Sys,
    graph: &'graph Graph,
    capabilities: Reach<'call>,
    hashes: &'call ContractHashes,
    main: &'call Commit,
    surveys: BTreeMap<ReleaseAddress, Survey>,
}

impl<'call, 'graph> JointPlanner<'call, 'graph> {
    /// A planner reading surveys and contract hashes at `main`.
    pub(crate) fn new(
        sys: &'call dyn Sys,
        graph: &'graph Graph,
        capabilities: Reach<'call>,
        hashes: &'call ContractHashes,
        main: &'call Commit,
    ) -> Self {
        Self {
            sys,
            graph,
            capabilities,
            hashes,
            main,
            surveys: BTreeMap::new(),
        }
    }

    /// Reads the survey of `subject`, reusing any survey already read during
    /// this planning pass.
    pub(crate) async fn survey(&mut self, subject: &Subject<'_>) -> Result<&Survey, Error> {
        let address = subject.address();
        if !self.surveys.contains_key(&address) {
            let survey =
                Survey::take(self.sys, self.graph, self.capabilities, subject, self.main).await?;
            self.surveys.insert(address.clone(), survey);
        }
        Ok(&self.surveys[&address])
    }

    /// Plans the release of `lead` to `target`: finds every peer whose live
    /// commit disagrees with a member's target, takes in each whose desired
    /// commit agrees, and evaluates every gate of every member against the
    /// others' targets.
    pub(crate) async fn plan(
        &mut self,
        lead: Subject<'graph>,
        survey: Survey,
        target: Commit,
    ) -> Result<JointPlan<'graph>, Error> {
        self.surveys.insert(lead.address(), survey.clone());
        let mut members = vec![Member {
            subject: lead,
            survey,
            target,
            gates: Vec::new(),
        }];
        let mut partners: Vec<JointPartner> = Vec::new();
        let mut index = 0;
        while index < members.len() {
            let planned = planned(&members);
            let (_, mismatches) = self.contract_gate(&members[index], &planned).await?;
            for mismatch in mismatches {
                let known = members
                    .iter()
                    .any(|member| member.subject.project.name == mismatch.peer)
                    || partners
                        .iter()
                        .any(|partner| partner.project == mismatch.peer);
                if known {
                    continue;
                }
                let address = ReleaseAddress {
                    project: mismatch.peer.clone(),
                    environment: members[0].subject.environment.name.clone(),
                };
                let subject = Subject::new(self.graph, &address)?;
                let survey = self.survey(&subject).await?.clone();
                let contract = &self.graph.workspace().contracts[&mismatch.contract];
                let desired = survey.desired.commit().cloned();
                let ready = match &desired {
                    Some(desired) => {
                        self.hashes
                            .hash(self.sys, self.capabilities, contract, desired)
                            .await?
                            == mismatch.target_hash
                    }
                    None => false,
                };
                partners.push(JointPartner {
                    project: mismatch.peer.clone(),
                    contract: mismatch.contract.clone(),
                    needs: mismatch.target_hash,
                    desired: desired.clone(),
                    ready,
                });
                if let Some(desired) = desired
                    && ready
                {
                    members.push(Member {
                        subject,
                        survey,
                        target: desired,
                        gates: Vec::new(),
                    });
                }
            }
            index += 1;
        }
        let planned = planned(&members);
        let mut all_gates = Vec::with_capacity(members.len());
        for member in &members {
            let mut gates = gate_report::own_gates(
                self.sys,
                self.graph,
                self.capabilities,
                &member.subject,
                &member.survey.desired,
                &member.target,
                self.main,
            )
            .await?;
            let (contract, _) = self.contract_gate(member, &planned).await?;
            gates.push(contract);
            all_gates.push(gates);
        }
        for (member, gates) in members.iter_mut().zip(all_gates) {
            member.gates = gates;
        }
        Ok(JointPlan { members, partners })
    }

    /// The gate *contract* of `member` when the projects of `planned` move to
    /// their commits and every other peer stays on what is live, with the
    /// instances of peers that disagree.
    async fn contract_gate(
        &mut self,
        member: &Member<'_>,
        planned: &BTreeMap<ProjectName, Commit>,
    ) -> Result<(GateReport, Vec<Mismatch>), Error> {
        let project = &member.subject.project.name;
        let contracts: Vec<_> = contract_hashes::binding(self.graph, project).collect();
        if contracts.is_empty() {
            let reason = format!("no contract binds {project}");
            return Ok((
                GateReport::new(Gate::Contract, GateState::Absent, reason),
                Vec::new(),
            ));
        }
        if let Some(report) = gate_report::waived(Gate::Contract, &member.survey.desired) {
            return Ok((report, Vec::new()));
        }
        let environment = &member.subject.environment.name;
        let mut mismatches = Vec::new();
        let mut moving_apart = Vec::new();
        let mut compatible = Vec::new();
        for contract in contracts {
            let target_hash = self
                .hashes
                .hash(self.sys, self.capabilities, contract, &member.target)
                .await?;
            for peer in contract.binds.iter().filter(|peer| *peer != project) {
                if let Some(peer_target) = planned.get(peer) {
                    let peer_hash = self
                        .hashes
                        .hash(self.sys, self.capabilities, contract, peer_target)
                        .await?;
                    if peer_hash != target_hash {
                        moving_apart.push(format!(
                            "{peer} moves to {peer_target} with another contract hash of `{}`",
                            contract.name
                        ));
                    }
                    continue;
                }
                let address = ReleaseAddress {
                    project: peer.clone(),
                    environment: environment.clone(),
                };
                let Ok(subject) = Subject::new(self.graph, &address) else {
                    continue;
                };
                let survey = self.survey(&subject).await?.clone();
                for (instance, live) in survey.rollout.instances.iter().zip(&survey.lives) {
                    let Some(live) = &live.commit else {
                        continue;
                    };
                    let live_hash = self
                        .hashes
                        .hash(self.sys, self.capabilities, contract, live)
                        .await?;
                    if live_hash == target_hash {
                        continue;
                    }
                    if let Some(check) = &contract.check
                        && self
                            .capabilities
                            .trusted
                            .compatible(self.sys, check, &member.target, live)
                            .await?
                    {
                        compatible.push(format!(
                            "{check} declares {} compatible with {peer} at {live}",
                            member.target
                        ));
                        continue;
                    }
                    mismatches.push(Mismatch {
                        contract: contract.name.clone(),
                        peer: peer.clone(),
                        instance: instance.clone(),
                        live: live.clone(),
                        live_hash,
                        target_hash,
                    });
                }
            }
        }
        let report = if let Some(reason) = moving_apart.first() {
            GateReport::new(Gate::Contract, GateState::Held, reason.clone())
        } else if let Some(first) = mismatches.first() {
            let place = first
                .instance
                .as_ref()
                .map_or_else(String::new, |instance| format!(" on {instance}"));
            GateReport::new(
                Gate::Contract,
                GateState::Held,
                format!(
                    "{} is live{place} at {} with contract hash {} of `{}`, and {} has {}: \
                     the release is joint and waits until a request for {} targets a \
                     commit with that hash, such as {}: request them together with `--with`",
                    first.peer,
                    first.live,
                    first.live_hash,
                    first.contract,
                    member.target,
                    first.target_hash,
                    first.peer,
                    member.target
                ),
            )
        } else if planned.len() > 1 {
            let names: Vec<&str> = planned
                .keys()
                .filter(|name| *name != project)
                .map(|name| name.as_str())
                .collect();
            GateReport::new(
                Gate::Contract,
                GateState::Passed,
                format!(
                    "a joint release with {} on one contract hash",
                    names.join(", ")
                ),
            )
        } else if let Some(reason) = compatible.first() {
            GateReport::new(Gate::Contract, GateState::Passed, reason.clone())
        } else {
            GateReport::new(
                Gate::Contract,
                GateState::Passed,
                "every bound project is live on the same contract hash",
            )
        };
        Ok((report, mismatches))
    }

    /// The newest commit up to `target` that changes the project and whose
    /// contract hashes equal what every peer is live on in every instance, so a
    /// release of it needs no partner; `None` when the peers disagree among
    /// themselves or no such commit is among the last [`ALONE_DEPTH`].
    pub(crate) async fn alone(
        &mut self,
        subject: &Subject<'_>,
        target: &Commit,
    ) -> Result<Option<Commit>, Error> {
        let project = &subject.project.name;
        let mut required: Vec<(&Contract, Hash)> = Vec::new();
        for contract in contract_hashes::binding(self.graph, project) {
            let mut live_hash: Option<Hash> = None;
            for peer in contract.binds.iter().filter(|peer| *peer != project) {
                let address = ReleaseAddress {
                    project: peer.clone(),
                    environment: subject.environment.name.clone(),
                };
                let Ok(peer) = Subject::new(self.graph, &address) else {
                    continue;
                };
                let survey = self.survey(&peer).await?.clone();
                for live in survey.lives.iter().filter_map(|live| live.commit.as_ref()) {
                    let hash = self
                        .hashes
                        .hash(self.sys, self.capabilities, contract, live)
                        .await?;
                    match live_hash {
                        Some(known) if known != hash => return Ok(None),
                        _ => live_hash = Some(hash),
                    }
                }
            }
            if let Some(hash) = live_hash {
                required.push((contract, hash));
            }
        }
        let folders = subject.folders(self.graph);
        let candidates = self
            .capabilities
            .history
            .commits(self.sys, None, target, &folders)
            .await?;
        for candidate in candidates.into_iter().take(ALONE_DEPTH) {
            let mut agrees = true;
            for (contract, hash) in &required {
                if self
                    .hashes
                    .hash(self.sys, self.capabilities, contract, &candidate)
                    .await?
                    != *hash
                {
                    agrees = false;
                    break;
                }
            }
            if agrees {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }
}

fn planned(members: &[Member<'_>]) -> BTreeMap<ProjectName, Commit> {
    members
        .iter()
        .map(|member| (member.subject.project.name.clone(), member.target.clone()))
        .collect()
}

/// How far back [`JointPlanner::alone`] looks among the commits that change the project.
const ALONE_DEPTH: usize = 100;
