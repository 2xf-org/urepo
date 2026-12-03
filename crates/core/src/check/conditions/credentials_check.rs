//! Deployment credentials check: credentials for deploying exist only in
//! continuous integration, never on developer laptops.

use std::collections::BTreeMap;

use urepo_sys::Sys;

use crate::actions;
use crate::check::check::{Check, CheckName, Findings};
use crate::check::github::conditions::Conditions;
use crate::check::github::deployment_environment::DeploymentEnvironment;
use crate::graph::Graph;
use crate::model::Workspace;
use crate::store::{SECRET_ACCESS_KEY, SESSION_TOKEN};

/// The variables that the command line of a hosting platform or a cloud
/// reads for a static token or key. A laptop that holds one can deploy
/// around every gate. They are checked when a project has a release table.
pub(crate) const PLATFORM_VARIABLES: [&str; 11] = [
    SECRET_ACCESS_KEY,
    SESSION_TOKEN,
    "AZURE_CLIENT_SECRET",
    "CLOUDFLARE_API_TOKEN",
    "DIGITALOCEAN_ACCESS_TOKEN",
    "FLY_API_TOKEN",
    "GOOGLE_CREDENTIALS",
    "HEROKU_API_KEY",
    "NETLIFY_AUTH_TOKEN",
    "RAILWAY_TOKEN",
    "VERCEL_TOKEN",
];

/// Whether `name` is a key of Amazon Web Services, which the remote store
/// also reads.
fn is_amazon(name: &str) -> bool {
    [SECRET_ACCESS_KEY, SESSION_TOKEN].contains(&name)
}

/// Looks at what a laptop holds and at the environments of the repository.
pub(crate) async fn run(
    sys: &dyn Sys,
    workspace: &Workspace,
    graph: Option<&Graph>,
    conditions: &dyn Conditions,
) -> Check {
    let mut findings = Findings::default();
    variables(sys, workspace, graph, &mut findings);
    environments(sys, workspace, conditions, &mut findings).await;
    findings.into_check(CheckName::DeploymentCredentials)
}

/// Outside continuous integration, each variable that a release task names
/// in `pass` or `secrets`, and each of [`PLATFORM_VARIABLES`], is a
/// credential a laptop should not hold. A value is never printed.
fn variables(sys: &dyn Sys, workspace: &Workspace, graph: Option<&Graph>, findings: &mut Findings) {
    if actions::running(sys) {
        findings
            .note("this is continuous integration, so the caller's variables are not inspected");
        return;
    }
    let Some(graph) = graph else {
        findings.not_checked(
            "which variables the tasks of releases name in `pass` and `secrets`: needs the graph to resolve",
        );
        return;
    };
    let releases_exist = graph.projects().any(|project| !project.releases.is_empty());
    if !releases_exist {
        return;
    }
    let mut named: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for project in graph.projects() {
        for table in project.releases.values() {
            let keys = [
                ("prepare", &table.prepare),
                ("before", &table.before),
                ("finally", &table.finally),
            ];
            for (key, references) in keys {
                for reference in references {
                    let Ok(addresses) = graph.resolve(&project.name, reference) else {
                        continue;
                    };
                    for address in addresses {
                        let Some(task) = graph.task(&address) else {
                            continue;
                        };
                        let lists = [("pass", &task.pass), ("secrets", &task.secrets)];
                        for (list, variables) in lists {
                            for variable in variables {
                                named.entry(variable.to_string()).or_default().push(format!(
                                    "`{list}` of task `{address}`, run by `release.{}.{key}` of {}",
                                    table.environment, project.name
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    let skip_amazon = workspace.store.remote.is_some();
    if skip_amazon {
        findings.note(
            "AWS_ variables are not inspected, since the remote store reads the bucket with them",
        );
    }
    for name in PLATFORM_VARIABLES {
        if !(skip_amazon && is_amazon(name)) {
            named
                .entry(name.to_owned())
                .or_default()
                .push("a credential that the platform's command line reads".to_owned());
        }
    }
    for (name, places) in named {
        if sys.variable(&name).is_some_and(|value| !value.is_empty()) {
            findings.problem(format!(
                "{name} is set outside continuous integration, as {}",
                places.join("; ")
            ));
        }
    }
}

/// Each deployment environment of GitHub that releases write to must limit
/// who may deploy to it.
async fn environments(
    sys: &dyn Sys,
    workspace: &Workspace,
    conditions: &dyn Conditions,
    findings: &mut Findings,
) {
    let found = match conditions.environments(sys).await {
        Ok(found) => found,
        Err(why) => {
            findings.not_checked(format!(
                "that the deployment environments of releases limit who may deploy: {why}"
            ));
            return;
        }
    };
    store_environments(sys, workspace, &found, findings);
    let used: Vec<_> = found
        .iter()
        .filter(|environment| {
            workspace.environments.iter().any(|release| {
                let name = release.name.as_str();
                environment.name == name
                    || environment
                        .name
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with(':'))
            })
        })
        .collect();
    if used.is_empty() {
        findings.note(
            "GitHub has no deployment environment of a release yet; the first release creates them",
        );
    }
    for environment in used.iter().filter(|environment| !environment.restricts()) {
        findings.problem(format!(
            "the deployment environment `{}` limits neither the branches nor the reviewers that may deploy to it",
            environment.name
        ));
    }
}

/// A check workflow that reaches the store with keys runs its jobs in the
/// GitHub environment `urepo-trusted` on the main branch and `urepo-pr` on
/// pull requests, and fails until both exist. `urepo-trusted` holds the
/// trusted key, so it must limit its deployment branches.
fn store_environments(
    sys: &dyn Sys,
    workspace: &Workspace,
    found: &[DeploymentEnvironment],
    findings: &mut Findings,
) {
    let Ok(workflow) = sys.read(&workspace.folder.join(actions::CHECK_WORKFLOW_PATH)) else {
        return;
    };
    if !String::from_utf8_lossy(&workflow).contains(actions::TRUSTED_ENVIRONMENT) {
        return;
    }
    let named = |name: &str| found.iter().find(|environment| environment.name == name);
    match named(actions::TRUSTED_ENVIRONMENT) {
        None => findings.problem(format!(
            "the check workflow runs in the GitHub environment `{}`, which does not exist: create it, limit its deployment branches to the main branch, and give it the trusted key",
            actions::TRUSTED_ENVIRONMENT
        )),
        Some(trusted) if !trusted.branch_policy => findings.problem(format!(
            "the GitHub environment `{}` holds the trusted key but limits no deployment branches: limit them to the main branch",
            actions::TRUSTED_ENVIRONMENT
        )),
        Some(_) => {}
    }
    if named(actions::PULL_REQUEST_ENVIRONMENT).is_none() {
        findings.problem(format!(
            "the check workflow runs pull requests in the GitHub environment `{}`, which does not exist: create it, with no secrets",
            actions::PULL_REQUEST_ENVIRONMENT
        ));
    }
}
