//! The workflows that run the checks and the deploys.

use std::fmt::Write as _;

use urepo_api::{Config, ForgeFile};

/// The check workflow, which needs nothing from the file.
const CHECK: &str = include_str!("workflows/check.yml");

/// The deploy workflow, up to the list of environments of its form.
const DEPLOY_HEAD: &str = include_str!("workflows/deploy-head.yml");

/// The deploy workflow, from the other events up to the environment of a
/// deploy that follows a check.
const DEPLOY_PLAN: &str = include_str!("workflows/deploy-plan.yml");

/// The deploy workflow, from the end of the plan job.
const DEPLOY_RUN: &str = include_str!("workflows/deploy-run.yml");

/// The workflows of a repository with `config`.
pub(crate) fn files(config: &Config) -> Vec<ForgeFile> {
    vec![
        ForgeFile {
            path: ".github/workflows/check.yml".to_owned(),
            text: CHECK.to_owned(),
        },
        ForgeFile {
            path: ".github/workflows/deploy.yml".to_owned(),
            text: deploy(config),
        },
    ]
}

/// The deploy workflow: a form with the environments in their order, and
/// `all@<first environment>` after each check of `main` that passed.
fn deploy(config: &Config) -> String {
    let mut text = String::from(DEPLOY_HEAD);
    for environment in &config.environments {
        let _ = writeln!(text, "          - {}", environment.name);
    }
    text.push_str(DEPLOY_PLAN);
    let first = config
        .environments
        .first()
        .map_or("", |environment| environment.name.as_str());
    let _ = writeln!(
        text,
        "          ENVIRONMENT: ${{{{ inputs.environment || github.event.client_payload.environment || '{first}' }}}}"
    );
    text.push_str(DEPLOY_RUN);
    text
}
