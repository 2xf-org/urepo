//! The workflows that run the checks and the deploys.

use std::fmt::Write as _;

use urepo_api::{Config, ForgeFile};

/// The file of the steps that a repository adds to each job that runs tasks.
pub(crate) const STEPS: &str = ".urepo/steps.yml";

/// The check workflow.
const CHECK: &str = include_str!("workflows/check.yml");

/// The deploy workflow, up to the list of environments of its form.
const DEPLOY_HEAD: &str = include_str!("workflows/deploy-head.yml");

/// The deploy workflow, from the other events up to the environment of a
/// deploy that follows a check.
const DEPLOY_PLAN: &str = include_str!("workflows/deploy-plan.yml");

/// The deploy workflow, from the end of the plan job.
const DEPLOY_RUN: &str = include_str!("workflows/deploy-run.yml");

/// The runner of a job when `[check]` names none.
const DEFAULT_RUNNER: &str = "ubuntu-latest";

/// The workflows of a repository with `config`, and with `steps`, the text
/// of [`STEPS`] when the repository has it. Every job runs on the runner of
/// `[check]`, installs the version of urepo that the file pins, and runs
/// `steps` before its tasks.
pub(crate) fn files(config: &Config, steps: Option<&str>) -> Vec<ForgeFile> {
    let runner = config.runner.as_deref().unwrap_or(DEFAULT_RUNNER);
    let steps: String = steps
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| format!("      {line}\n"))
        .collect();
    let on_runner = |text: &str| {
        text.replace("@RUNNER@", runner)
            .replace("@VERSION@", &config.urepo)
            .replace("@STEPS@", &steps)
    };
    vec![
        ForgeFile {
            path: ".github/workflows/check.yml".to_owned(),
            text: on_runner(CHECK),
        },
        ForgeFile {
            path: ".github/workflows/deploy.yml".to_owned(),
            text: on_runner(&deploy(config)),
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
