//! Approver identity check: coding agents have their own GitHub identity and
//! cannot appear as human approvers.
//!
//! Because no configuration key enumerates coding agents, this check verifies
//! that no `approvers` entry is a bot or app and that each entry resolves to a
//! user account or a team in the repository's organization. A workflow's
//! own account (`github-actions[bot]`) is caught the same way.

use std::collections::BTreeSet;

use urepo_sys::Sys;

use crate::check::check::{Check, CheckName, Findings};
use crate::check::github::account::AccountKind;
use crate::check::github::conditions::Conditions;
use crate::check::github::repository_facts::RepositoryFacts;
use crate::check::github::unanswered::Unanswered;
use crate::graph::Graph;
use crate::model::Workspace;

/// Every account and team any gate of any environment or release table
/// lists in `approvers`.
pub(crate) fn approvers(workspace: &Workspace, graph: Option<&Graph>) -> BTreeSet<String> {
    let mut listed: BTreeSet<String> = workspace
        .environments
        .iter()
        .flat_map(|environment| environment.gates.approvers.clone())
        .collect();
    for project in graph.into_iter().flat_map(Graph::projects) {
        for table in project.releases.values() {
            listed.extend(table.gates.approvers.clone());
        }
    }
    listed
}

/// Checks each approver against the names of bots and against GitHub.
pub(crate) async fn run(
    sys: &dyn Sys,
    workspace: &Workspace,
    graph: Option<&Graph>,
    conditions: &dyn Conditions,
    repository: Result<&RepositoryFacts, &Unanswered>,
) -> Check {
    let mut findings = Findings::default();
    let listed = approvers(workspace, graph);
    if graph.is_none() {
        findings.not_checked(
            "the approvers of release tables in project files: needs the graph to resolve",
        );
    }
    if listed.is_empty() {
        findings.note("no environment or release table lists approvers");
        return findings.into_check(CheckName::AgentIdentity);
    }
    let mut remaining: Vec<&String> = Vec::new();
    for entry in &listed {
        if entry.contains("[bot]") {
            findings.problem(format!(
                "`{entry}` is a bot account and is listed in approvers; agents use an account that no approvers lists"
            ));
        } else {
            remaining.push(entry);
        }
    }
    if let Err(why) = resolve(sys, conditions, repository, &remaining, &mut findings).await {
        findings.not_checked(format!(
            "that every approver is an account or a team of the organization, and none is a bot: {why}"
        ));
    }
    findings.into_check(CheckName::AgentIdentity)
}

/// Asks GitHub about each entry, stopping at the first question it cannot
/// ask.
async fn resolve(
    sys: &dyn Sys,
    conditions: &dyn Conditions,
    repository: Result<&RepositoryFacts, &Unanswered>,
    entries: &[&String],
    findings: &mut Findings,
) -> Result<(), Unanswered> {
    if entries.is_empty() {
        return Ok(());
    }
    let owner = &repository.map_err(Clone::clone)?.owner;
    for entry in entries {
        if let Some((organization, team)) = entry.split_once('/') {
            if !organization.eq_ignore_ascii_case(owner) {
                findings.problem(format!(
                    "the team `{entry}` is not a team of {owner}, the organization of the repository"
                ));
            } else if !conditions.team_exists(sys, organization, team).await? {
                findings.problem(format!("{owner} has no team `{team}`, listed in approvers"));
            }
            continue;
        }
        match conditions.account(sys, entry).await? {
            None => findings.problem(format!("`{entry}` in approvers is not a GitHub account")),
            Some(account) => match account.kind {
                AccountKind::User => {}
                AccountKind::Bot => findings.problem(format!(
                    "`{entry}` is a bot account and is listed in approvers; agents use an account that no approvers lists"
                )),
                AccountKind::Organization => findings.problem(format!(
                    "`{entry}` in approvers is an organization, which cannot review"
                )),
            },
        }
    }
    Ok(())
}
