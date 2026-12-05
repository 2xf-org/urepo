//! Requests as GitHub holds them: runs of the release workflow that a
//! `workflow_dispatch` started. The workflow's `run-name` writes the dispatch
//! inputs into the name of the run, and urepo reads the name back.

use serde_json::json;
use urepo_old_core::model::ReleaseAddress;
use urepo_old_core::release::{Ask, ReleaseError, Request, Scope};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Run};

/// The file name of the release workflow, which the extension generates.
pub(crate) const RELEASE_WORKFLOW: &str = "release.yml";

/// The `run-name` of the release workflow: an expression that writes the
/// dispatch inputs as [`run_name`] writes an [`Ask`], and `release` for a
/// run that another event started.
pub(crate) const RUN_NAME_EXPRESSION: &str = "${{ github.event_name == 'workflow_dispatch' && format('release {0}@{1}', inputs.project, inputs.environment) || 'release' }}";

/// The name of the run that asks for `ask`:
/// `release <project>@<environment>`.
pub(crate) fn run_name(ask: &Ask) -> String {
    format!("release {}", ask.scope)
}

/// Reads a run's name back into what it asks, or `None` for any name
/// [`run_name`] does not write, such as the name of a run another event
/// started.
pub(crate) fn from_run_name(name: &str) -> Option<Ask> {
    let scope = Scope::parse(name.strip_prefix("release ")?)?;
    Some(Ask { scope })
}

/// The inputs of the dispatch that asks for `ask`, every value a string.
fn dispatch_inputs(ask: &Ask) -> serde_json::Value {
    let project = ask
        .scope
        .project
        .as_ref()
        .map_or(Scope::ALL, |project| project.as_str());
    json!({
        "project": project,
        "environment": ask.scope.environment.as_str(),
    })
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

    fn ask(scope: &str) -> Ask {
        Ask {
            scope: Scope::parse(scope).expect("a scope"),
        }
    }

    #[test]
    fn a_run_name_reads_back_what_it_writes() {
        for name in ["release hub/api@prod", "release all@qa"] {
            let ask = from_run_name(name).expect("a request");
            assert_eq!(run_name(&ask), name);
        }
        assert_eq!(
            from_run_name("release all@qa"),
            Some(ask("all@qa")),
            "`all` names every project"
        );
    }

    #[test]
    fn a_name_that_asks_for_no_valid_request_reads_as_none() {
        for name in [
            "release",
            "Release on push",
            "release hub prod",
            "release hub@prod 7c1e0d4a",
            "release hub@prod extra",
        ] {
            assert_eq!(from_run_name(name), None, "{name}");
        }
    }

    #[test]
    fn a_dispatch_sends_the_project_and_the_environment() {
        assert_eq!(
            dispatch_inputs(&ask("hub/api@prod")),
            json!({"project": "hub/api", "environment": "prod"})
        );
        assert_eq!(
            dispatch_inputs(&ask("all@qa")),
            json!({"project": "all", "environment": "qa"})
        );
    }
}
