//! The deploys: the deploy workflow, the record of each deploy as a GitHub
//! deployment, requests, the person who asks, and the registry.

mod deployments;
mod person;
mod workflow;

use serde::Deserialize;
use serde_json::json;
use urepo_api::{DeployRecord, DeployState, ExtensionError, ForgeDeploys, Job, Person, Request};
use urepo_sys::{BoxFuture, Method, Sys};

use crate::GitHub;
use crate::api::Api;

pub(crate) use workflow::file;

/// The events that start the deploy workflow.
const DEPLOY_EVENTS: [&str; 3] = ["workflow_dispatch", "repository_dispatch", "workflow_run"];

impl ForgeDeploys for GitHub {
    fn record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<DeployRecord>, ExtensionError>> {
        Box::pin(
            async move { deployments::list(&self.api(sys).await?, project, environment).await },
        )
    }

    fn add_record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        deployment: &'a DeployRecord,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let run = sys
                .variable("GITHUB_RUN_ID")
                .filter(|run| !run.trim().is_empty());
            deployments::add(&self.api(sys).await?, deployment, run).await
        })
    }

    fn set_state<'a>(
        &'a self,
        sys: &'a dyn Sys,
        id: &'a str,
        state: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move { deployments::set_state(&self.api(sys).await?, id, state).await })
    }

    fn request<'a>(
        &'a self,
        sys: &'a dyn Sys,
        request: &'a Request,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move { send_request(&self.api(sys).await?, request).await })
    }

    fn only_main<'a>(
        &'a self,
        sys: &'a dyn Sys,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move { only_main(&self.api(sys).await?, environment).await })
    }

    /// The package of `project` in the GitHub registry of the repository,
    /// `ghcr.io/<owner>/<name>/<project>`, in lower case, as the registry
    /// requires.
    fn registry<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            self.api(sys).await?;
            let settings = self.settings.get().expect("the API read the settings");
            Ok(format!("ghcr.io/{}/{project}", settings.repository).to_lowercase())
        })
    }

    fn person<'a>(&'a self, sys: &'a dyn Sys) -> BoxFuture<'a, Result<Person, ExtensionError>> {
        Box::pin(person::read(sys, &self.root))
    }

    /// A job of GitHub Actions has `GITHUB_ACTIONS` set to `true`. Its
    /// branch is the head branch of a pull request, or else the branch of
    /// `GITHUB_REF`. It deploys when it runs a workflow file of `main`, on
    /// `main`, for an event of the deploy workflow. The check workflow runs
    /// on a push or a pull request.
    fn job(&self, sys: &dyn Sys) -> Job {
        let variable = |name: &str| sys.variable(name).unwrap_or_default();
        if variable("GITHUB_ACTIONS") != "true" {
            return Job::Laptop;
        }
        let reference = variable("GITHUB_REF");
        let head = variable("GITHUB_HEAD_REF");
        let branch = if head.is_empty() {
            reference
                .strip_prefix("refs/heads/")
                .unwrap_or(&reference)
                .to_owned()
        } else {
            head
        };
        let deploys = branch == "main"
            && reference == "refs/heads/main"
            && variable("GITHUB_WORKFLOW_REF").ends_with("@refs/heads/main")
            && DEPLOY_EVENTS.contains(&variable("GITHUB_EVENT_NAME").as_str());
        Job::Ci { branch, deploys }
    }
}

/// Asks GitHub to run the deploy workflow of `main` for `request`, with a
/// `repository_dispatch` event. The deploy job reads `approve` and `force`.
/// It takes the person who asks from the actors of its run, and not from
/// `by`, which only shows who asked.
async fn send_request(api: &Api<'_>, request: &Request) -> Result<(), ExtensionError> {
    let body = json!({
        "event_type": "urepo-deploy",
        "client_payload": {
            "project": request.project,
            "environment": request.environment,
            "commit": request.commit.as_str(),
            "approve": request.approve,
            "force": request.force,
            "by": request.by,
        },
    });
    api.send(Method::Post, &api.repository("/dispatches"), Some(&body))
        .await?;
    Ok(())
}

/// The deploy branch policy of a GitHub environment.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Policy {
    protected_branches: bool,
    custom_branch_policies: bool,
}

/// A GitHub environment, as far as urepo reads it.
#[derive(Deserialize)]
struct Environment {
    deployment_branch_policy: Option<Policy>,
}

/// One branch rule of a GitHub environment.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Branch {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

/// The branch rules of a GitHub environment.
#[derive(Deserialize)]
struct Branches {
    branch_policies: Vec<Branch>,
}

/// `Ok` when the GitHub environment `environment` accepts deploys only from
/// `main`: its policy names branches, and the only one is `main`.
async fn only_main(api: &Api<'_>, environment: &str) -> Result<(), ExtensionError> {
    let path = format!("/environments/{environment}");
    let found: Environment = api.get(&api.repository(&path)).await?;
    let custom = found.deployment_branch_policy
        == Some(Policy {
            protected_branches: false,
            custom_branch_policies: true,
        });
    let branches: Branches = api
        .get(&api.repository(&format!("{path}/deployment-branch-policies")))
        .await?;
    let main = [Branch {
        name: "main".to_owned(),
        kind: "branch".to_owned(),
    }];
    if custom && branches.branch_policies == main {
        Ok(())
    } else {
        Err(ExtensionError::new(format!(
            "{environment} accepts deploys from branches other than main\n  fix: on GitHub, let {environment} accept only main, in Settings, Environments, {environment}, Deployment branches"
        )))
    }
}

#[cfg(test)]
mod tests;
