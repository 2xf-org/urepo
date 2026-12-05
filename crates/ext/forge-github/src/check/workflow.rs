//! The check workflow.

use urepo_api::{Config, ForgeFile, Project};

/// The check workflow, with `@RUNNER@` and `@VERSION@` to fill.
const CHECK: &str = include_str!("check.yml");

/// The runner of a job when `[check]` names none.
pub(crate) const DEFAULT_RUNNER: &str = "ubuntu-latest";

/// `text` with the runner of `[check]` and the version of urepo that the
/// file pins.
pub(crate) fn fill(text: &str, config: &Config) -> String {
    let runner = config.runner.as_deref().unwrap_or(DEFAULT_RUNNER);
    text.replace("@RUNNER@", runner)
        .replace("@VERSION@", &config.urepo)
}

/// The check workflow of a repository with `config`. Every job runs on the
/// runner of `[check]`, and installs the version of urepo that the file
/// pins. urepo installs the dependencies of each workspace before its first
/// task. The check has one job for each project that has work.
pub(crate) fn file(config: &Config, _projects: &[Project]) -> ForgeFile {
    ForgeFile {
        path: ".github/workflows/check.yml".to_owned(),
        text: fill(CHECK, config),
    }
}
