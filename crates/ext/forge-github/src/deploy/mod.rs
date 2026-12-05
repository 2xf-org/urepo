//! The deploys: the deploy workflow, the record of each deploy as a GitHub
//! deployment, and requests.

mod deployments;
mod workflow;

use serde_json::json;
use urepo_api::{ExtensionError, Request};
use urepo_sys::Method;

use crate::api::Api;

pub(crate) use deployments::{add, list, set_state};
pub(crate) use workflow::file;

/// Asks GitHub to run the deploy workflow of `main` for `request`, with a
/// `repository_dispatch` event.
pub(crate) async fn request(api: &Api<'_>, request: &Request) -> Result<(), ExtensionError> {
    if request.approve {
        return Err(ExtensionError::not_built("urepo deploy --approve"));
    }
    if request.force.is_some() {
        return Err(ExtensionError::not_built("urepo deploy --force"));
    }
    let body = json!({
        "event_type": "urepo-deploy",
        "client_payload": {
            "project": request.project,
            "environment": request.environment,
            "commit": request.commit.as_str(),
        },
    });
    api.send(Method::Post, &api.repository("/dispatches"), Some(&body))
        .await?;
    Ok(())
}

/// The login of the person who runs urepo.
pub(crate) fn person() -> Result<String, ExtensionError> {
    Err(ExtensionError::not_built("the login of a person on GitHub"))
}

/// Whether the GitHub environment `environment` accepts only `main`.
pub(crate) fn only_main(_environment: &str) -> Result<bool, ExtensionError> {
    Err(ExtensionError::not_built(
        "the branch rules of a GitHub environment",
    ))
}

/// Where the images of `project` go: `ghcr.io/<owner>/<repository>/<project>`.
pub(crate) fn registry(_project: &str) -> Result<String, ExtensionError> {
    Err(ExtensionError::not_built("the registry of GitHub"))
}
