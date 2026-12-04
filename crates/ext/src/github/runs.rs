//! Requests as GitHub holds them: runs of the release workflow that a
//! `workflow_dispatch` started. The workflow's `run-name` writes the dispatch
//! inputs into the name of the run, and urepo reads the name back.

use serde_json::json;
use urepo_core::model::{Gate, ReleaseAddress};
use urepo_core::release::{Ask, ReleaseError, Request, Scope, Waiver};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Run};

/// The file name of the release workflow, which the extension generates.
pub(crate) const RELEASE_WORKFLOW: &str = "release.yml";

/// The value of the `override` input that waives no gate.
pub(crate) const NO_OVERRIDE: &str = "none";

/// The `run-name` of the release workflow: an expression that writes the
/// dispatch inputs as [`run_name`] writes an [`Ask`], and `release` for a
/// run that another event started.
pub(crate) const RUN_NAME_EXPRESSION: &str = "${{ github.event_name == 'workflow_dispatch' && format('release {0}@{1}{2}{3}', inputs.project, inputs.environment, inputs.commit && format(' {0}', inputs.commit) || '', inputs.override == 'after' && format(' override after because {0}', inputs.reason) || '') || 'release' }}";

/// The name of the run that asks for `ask`:
/// `release <project>@<environment>`, then ` <commit>` when the request
/// names one, then ` override <gate> because <reason>` when it waives a
/// gate.
pub(crate) fn run_name(ask: &Ask) -> String {
    let mut name = format!("release {}", ask.scope);
    if let Some(commit) = &ask.commit {
        name.push_str(&format!(" {commit}"));
    }
    if let Some(waiver) = &ask.waiver {
        name.push_str(&format!(
            " override {} because {}",
            waiver.gate, waiver.reason
        ));
    }
    name
}

/// Reads a run's name back into what it asks, or `None` for any name
/// [`run_name`] does not write, such as the name of a run another event
/// started, or of one that waives a gate that cannot be waived or gives no
/// reason.
pub(crate) fn from_run_name(name: &str) -> Option<Ask> {
    let rest = name.strip_prefix("release ")?;
    let (scope, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (commit, rest) = match rest.split_once(' ').unwrap_or((rest, "")) {
        ("override", _) | ("", _) => (None, rest),
        (commit, rest) => (Some(commit.parse().ok()?), rest),
    };
    let waiver = if rest.is_empty() {
        None
    } else {
        let rest = rest.strip_prefix("override ")?;
        let (gate, reason) = rest.split_once(" because ")?;
        let gate: Gate = gate.parse().ok()?;
        let reason = reason.trim();
        if !gate.waivable() || reason.is_empty() {
            return None;
        }
        Some(Waiver {
            gate,
            reason: reason.to_owned(),
        })
    };
    Some(Ask {
        scope: Scope::parse(scope)?,
        commit,
        waiver,
    })
}

/// The inputs of the dispatch that asks for `ask`: every value a string,
/// `commit` only when the request names one, and `override` and `reason`
/// only when it waives a gate. The workflow gives an input that is left out
/// its default: an empty commit, and [`NO_OVERRIDE`].
fn dispatch_inputs(ask: &Ask) -> serde_json::Value {
    let project = ask
        .scope
        .project
        .as_ref()
        .map_or(Scope::ALL, |project| project.as_str());
    let mut inputs = json!({
        "project": project,
        "environment": ask.scope.environment.as_str(),
    });
    if let Some(commit) = &ask.commit {
        inputs["commit"] = commit.as_str().into();
    }
    if let Some(waiver) = &ask.waiver {
        inputs["override"] = waiver.gate.as_str().into();
        inputs["reason"] = waiver.reason.clone().into();
    }
    inputs
}

/// The newest request that covers `address`: of the runs of the release
/// workflow a `workflow_dispatch` started on `branch`, newest first, the
/// first whose name asks for `address` or for every project of its
/// environment, whatever its conclusion. It reads one page after another and
/// stops at the first match.
pub(crate) async fn newest_request(
    api: &Api<'_>,
    address: &ReleaseAddress,
    branch: &str,
) -> Result<Option<Request>, ReleaseError> {
    let list = Call::new(
        Method::Get,
        api.repository(&format!("/actions/workflows/{RELEASE_WORKFLOW}/runs")),
        "actions: read",
    )
    .query("event", "workflow_dispatch")
    .query("branch", branch)
    .query("per_page", "100");
    let mut pages = api.paged(&list, Some("workflow_runs"));
    while let Some(runs) = pages.next::<Run>().await? {
        for run in runs {
            let Some(ask) = from_run_name(&run.display_title) else {
                continue;
            };
            if !ask.scope.covers(address) {
                continue;
            }
            let actor = run
                .triggering_actor
                .or(run.actor)
                .map(|account| account.login)
                .unwrap_or_default();
            return Ok(Some(Request {
                ask,
                actor,
                id: run.id,
                created: wire::timestamp(&run.created_at)?,
                head: wire::commit_of(&run.head_sha)?,
            }));
        }
    }
    Ok(None)
}

/// Dispatches the release workflow on `branch` to ask for `ask`.
pub(crate) async fn dispatch(api: &Api<'_>, branch: &str, ask: &Ask) -> Result<(), ReleaseError> {
    let dispatch = Call::new(
        Method::Post,
        api.repository(&format!("/actions/workflows/{RELEASE_WORKFLOW}/dispatches")),
        "actions: write",
    )
    .body(json!({"ref": branch, "inputs": dispatch_inputs(ask)}));
    api.send(&dispatch).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(scope: &str, commit: Option<&str>, reason: Option<&str>) -> Ask {
        Ask {
            scope: Scope::parse(scope).expect("a scope"),
            commit: commit.map(|commit| commit.parse().expect("a commit")),
            waiver: reason.map(|reason| Waiver {
                gate: Gate::After,
                reason: reason.to_owned(),
            }),
        }
    }

    #[test]
    fn a_run_name_reads_back_what_it_writes() {
        for (ask, name) in [
            (
                ask("hub/api@prod", Some("7c1e0d4a9b1f"), None),
                "release hub/api@prod 7c1e0d4a9b1f",
            ),
            (ask("hub/api@prod", None, None), "release hub/api@prod"),
            (ask("all@qa", None, None), "release all@qa"),
            (
                ask(
                    "hub/api@prod",
                    Some("7c1e0d4a9b1f"),
                    Some("qa is down, hotfix"),
                ),
                "release hub/api@prod 7c1e0d4a9b1f override after because qa is down, hotfix",
            ),
            (
                ask("all@prod", None, Some("qa is down")),
                "release all@prod override after because qa is down",
            ),
        ] {
            assert_eq!(run_name(&ask), name);
            assert_eq!(from_run_name(name), Some(ask));
        }
    }

    #[test]
    fn a_name_that_asks_for_no_valid_request_reads_as_none() {
        for name in [
            "release",
            "Release on push",
            "release hub prod 7c1e0d4a",
            "release hub@prod 7C1E0D4A",
            "release hub@prod 7c1e0d4a extra",
            "release hub@prod 7c1e0d4a override after because ",
            "release hub@prod override after because ",
            "release hub@prod 7c1e0d4a override checks because it is late",
            "release hub@prod 7c1e0d4a override after",
        ] {
            assert_eq!(from_run_name(name), None, "{name}");
        }
    }

    #[test]
    fn a_dispatch_sends_a_commit_and_a_waiver_only_when_there_is_one() {
        assert_eq!(
            dispatch_inputs(&ask("hub/api@prod", Some("7c1e0d4a9b1f"), None)),
            json!({"project": "hub/api", "environment": "prod", "commit": "7c1e0d4a9b1f"})
        );
        assert_eq!(
            dispatch_inputs(&ask("all@qa", None, Some("hotfix"))),
            json!({"project": "all", "environment": "qa", "override": "after", "reason": "hotfix"})
        );
    }
}
