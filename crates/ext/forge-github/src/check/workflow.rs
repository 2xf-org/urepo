//! The check workflow.

use urepo_api::{Config, ForgeFile, Project};

use crate::fill;

/// The check workflow, with `@RUNNER@` and `@VERSION@` to fill.
const CHECK: &str = include_str!("check.yml");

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
