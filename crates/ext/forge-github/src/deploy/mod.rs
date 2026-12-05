//! The deploys: the deploy workflow, the record of each deploy as a GitHub
//! deployment, requests, the person who asks, and the registry.

mod deployments;
mod person;
mod record;
mod workflow;

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;
use urepo_api::{
    DeployRecord, DeployState, ExtensionError, ForgeDeploys, Job, Person, RegistryLogin, Request,
};
use urepo_sys::{BoxFuture, Method, Sys, percent_encode};

use crate::GitHub;
use crate::api::Api;

pub(crate) use deployments::Runs;
pub(crate) use workflow::{check_secrets, file};

/// The host of the registry of GitHub.
const REGISTRY: &str = "ghcr.io";

/// The variable that holds the token of a job, which can push to the
/// registry when the job has `packages: write`.
const JOB_TOKEN: &str = "GITHUB_TOKEN";

/// The events that start the deploy workflow.
const DEPLOY_EVENTS: [&str; 3] = ["workflow_dispatch", "repository_dispatch", "workflow_run"];

impl ForgeDeploys for GitHub {
    fn record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<DeployRecord>, ExtensionError>> {
        Box::pin(async move {
            let own = self.own(sys)?.map(|(_, folder)| folder);
            deployments::list(self, sys, own.as_deref(), project, environment).await
        })
    }

    fn add_record<'a>(
        &'a self,
        sys: &'a dyn Sys,
        deployment: &'a DeployRecord,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let own = self.own(sys)?;
            let (run, folder) = own.map_or((None, None), |(run, folder)| (Some(run), Some(folder)));
            let api = self.api(sys).await?;
            deployments::add(&api, sys, deployment, run, folder.as_deref()).await
        })
    }

    fn set_state<'a>(
        &'a self,
        sys: &'a dyn Sys,
        id: &'a str,
        state: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            let folder = self.own(sys)?.map(|(_, folder)| folder);
            let api = self.api(sys).await?;
            deployments::set_state(&api, sys, id, state, folder.as_deref()).await
        })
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
            Ok(format!("{REGISTRY}/{}/{project}", settings.repository).to_lowercase())
        })
    }

    /// In a job of GitHub Actions, docker logs in to `ghcr.io` as the actor
    /// of the run, with the token of the job, `GITHUB_TOKEN`. On a laptop,
    /// docker uses its own login.
    fn registry_login(&self, sys: &dyn Sys) -> Option<RegistryLogin> {
        let variable = |name: &str| sys.variable(name).filter(|value| !value.trim().is_empty());
        if variable("GITHUB_ACTIONS").as_deref() != Some("true") || variable(JOB_TOKEN).is_none() {
            return None;
        }
        Some(RegistryLogin {
            host: REGISTRY.to_owned(),
            user: variable("GITHUB_ACTOR").unwrap_or_else(|| "urepo".to_owned()),
            password: JOB_TOKEN.to_owned(),
        })
    }

    fn person<'a>(&'a self, sys: &'a dyn Sys) -> BoxFuture<'a, Result<Person, ExtensionError>> {
        Box::pin(person::read(sys, &self.root))
    }

    /// A job of GitHub Actions has `GITHUB_ACTIONS` set to `true`. Its
    /// branch is the branch of `GITHUB_REF`; a pull request, a merge queue,
    /// and a tag give a name that is never `main`, such as `pull/7/merge` or
    /// `tags/main`. It deploys when it runs the deploy workflow of `main`,
    /// on the branch `main`, for an event of the deploy workflow. The
    /// variables are a guard and not a boundary: the branch rules of each
    /// environment keep its secrets from other branches, and the record
    /// trusts only runs whose head commit is on `main`.
    fn job(&self, sys: &dyn Sys) -> Job {
        let variable = |name: &str| sys.variable(name).unwrap_or_default();
        if variable("GITHUB_ACTIONS") != "true" {
            return Job::Laptop;
        }
        let reference = variable("GITHUB_REF");
        let branch_ref = variable("GITHUB_REF_TYPE") == "branch";
        let branch = match reference.strip_prefix("refs/heads/") {
            Some(branch) if branch_ref => branch.to_owned(),
            _ => reference
                .strip_prefix("refs/")
                .unwrap_or(&reference)
                .to_owned(),
        };
        let deploys = branch == "main"
            && variable("GITHUB_WORKFLOW_REF")
                .ends_with("/.github/workflows/deploy.yml@refs/heads/main")
            && DEPLOY_EVENTS.contains(&variable("GITHUB_EVENT_NAME").as_str());
        Job::Ci { branch, deploys }
    }

    fn pushes_main(&self, sys: &dyn Sys) -> bool {
        let variable = |name: &str| sys.variable(name).unwrap_or_default();
        variable("GITHUB_ACTIONS") == "true"
            && variable("GITHUB_EVENT_NAME") == "push"
            && variable("GITHUB_REF") == "refs/heads/main"
    }
}

impl GitHub {
    /// In a deploy job, its run, `GITHUB_RUN_ID`, and the folder where it
    /// writes its deploys, `UREPO_DEPLOYS`. Elsewhere `None`.
    fn own(&self, sys: &dyn Sys) -> Result<Option<(String, PathBuf)>, ExtensionError> {
        if !matches!(self.job(sys), Job::Ci { deploys: true, .. }) {
            return Ok(None);
        }
        let run = sys
            .variable("GITHUB_RUN_ID")
            .filter(|run| !run.trim().is_empty());
        match (run, record::folder(sys)) {
            (Some(run), Some(folder)) => Ok(Some((run, folder))),
            _ => Err(ExtensionError::new(format!(
                "this deploy job cannot keep its deploys, because GITHUB_RUN_ID or {} is not set\n  fix: urepo init, to write the deploy workflow again",
                record::FOLDER
            ))),
        }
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

/// Whether `main` is protected, as anyone who can read the repository
/// sees it.
#[derive(Deserialize)]
struct MainBranch {
    #[serde(default)]
    protected: bool,
}

/// `Ok` when `main` is protected, and the GitHub environment `environment`
/// accepts deploys only from `main`: its policy names branches, and the
/// only one is `main`. An environment with no policy accepts every branch.
async fn only_main(api: &Api<'_>, environment: &str) -> Result<(), ExtensionError> {
    let main: MainBranch = api.get(&api.repository("/branches/main")).await?;
    if !main.protected {
        return Err(ExtensionError::new(
            "main is not protected, so anyone who can push can deploy\n  fix: on GitHub, protect main with a required review and the required check result, in Settings, Branches",
        ));
    }
    let path = format!("/environments/{}", percent_encode(environment));
    let every_branch = || {
        ExtensionError::new(format!(
            "{environment} accepts deploys from every branch\n  fix: on GitHub, let {environment} accept only main, in Settings, Environments, {environment}, Deployment branches"
        ))
    };
    let Some(found) = api.find::<Environment>(&api.repository(&path)).await? else {
        return Err(every_branch());
    };
    let custom = found.deployment_branch_policy
        == Some(Policy {
            protected_branches: false,
            custom_branch_policies: true,
        });
    if !custom {
        return Err(every_branch());
    }
    let Some(branches) = api
        .find::<Branches>(&api.repository(&format!("{path}/deployment-branch-policies")))
        .await?
    else {
        return Err(every_branch());
    };
    let main = [Branch {
        name: "main".to_owned(),
        kind: "branch".to_owned(),
    }];
    if branches.branch_policies == main {
        Ok(())
    } else {
        Err(ExtensionError::new(format!(
            "{environment} accepts deploys from branches other than main\n  fix: on GitHub, let {environment} accept only main, in Settings, Environments, {environment}, Deployment branches"
        )))
    }
}

#[cfg(test)]
mod tests;
