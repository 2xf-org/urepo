//! The check workflow.
//!
//! The job `plan` checks that the workflows agree with `urepo.toml`, puts
//! back the task results of `main`, and plans the jobs from the JSON of
//! `urepo run --dry-run`: one unit for each workspace that has work, on each
//! runner that its tasks name, and one more for each shard of a task that
//! has work. GitHub runs at most 256 jobs of one matrix, so above that the
//! plan joins units, shards too, into at most 256 jobs. Each job has the
//! same steps for any number of projects: it puts back one entry of task
//! results and one of the folders that the languages keep, runs each of its
//! units, and writes the mark of each project from the results of the
//! tasks of that project. The table of each unit goes to the summary of
//! the run. Only a check of a push to the branch `main` uploads the marks
//! and the new results, and saves the kept folders. The job `result` passes
//! only when every job passed and no task would fail before it runs, writes
//! the marks, and saves one entry of task results for the run. A project
//! whose task would fail before it runs gets no job and a failed mark, and
//! the other projects run. A job gets a secret only when a task names it in
//! `secrets`, and GitHub gives none to a pull request from a fork. With a
//! bucket in `[cache]`, the jobs of a push to `main` run in the GitHub
//! environment `main`, which holds the key of the bucket.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::json;
use urepo_api::{Config, ForgeFile, Project};

use crate::fill;

/// The check workflow, with `@RUNNER@`, `@VERSION@`, `@INSTALL@`,
/// `@RUN_ON@`, `@RUNNERS@`, `@WORKSPACES@`, `@SECRETS@`, `@ENVIRONMENT@`,
/// and `@BUCKET@` to fill.
const CHECK: &str = include_str!("check.yml");

/// The GitHub environment that holds the key of the bucket, which only the
/// jobs of a push to `main` use.
const MAIN_ENVIRONMENT: &str = "    environment: ${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && github.ref_type == 'branch' && 'main' || '' }}\n";

/// The check workflow of a repository with `config` and `projects`.
pub(crate) fn file(config: &Config, projects: &[Project]) -> ForgeFile {
    let runners = runners(projects);
    let run_on = if runners.is_empty() {
        "@RUNNER@"
    } else {
        "${{ matrix.runner }}"
    };
    let mut secrets = String::new();
    for name in secrets_of(projects) {
        let _ = writeln!(secrets, "          {name}: ${{{{ secrets.{name} }}}}");
    }
    let (environment, bucket) = if config.cache.is_some() {
        (MAIN_ENVIRONMENT, crate::bucket_keys())
    } else {
        ("", String::new())
    };
    let text = CHECK
        .replace("@SECRETS@", &secrets)
        .replace("@ENVIRONMENT@", environment)
        .replace("@BUCKET@", &bucket)
        .replace("@RUN_ON@", run_on)
        .replace("@RUNNERS@", &quoted(&json!(runners).to_string()))
        .replace(
            "@WORKSPACES@",
            &quoted(&json!(workspaces(projects)).to_string()),
        );
    ForgeFile {
        path: ".github/workflows/check.yml".to_owned(),
        text: fill(&text, config),
    }
}

/// The names that the tasks of `projects` name in `secrets`, each one time.
fn secrets_of(projects: &[Project]) -> BTreeSet<&str> {
    projects
        .iter()
        .flat_map(|project| &project.tasks)
        .flat_map(|task| &task.secrets)
        .map(String::as_str)
        .collect()
}

/// The runner of each task that names its own, by `project:task`.
fn runners(projects: &[Project]) -> BTreeMap<String, String> {
    projects
        .iter()
        .flat_map(|project| {
            project.tasks.iter().filter_map(|task| {
                let runner = task.runner.clone()?;
                Some((format!("{}:{}", project.name, task.name), runner))
            })
        })
        .collect()
}

/// The folders that a job of each workspace keeps between runs, one on each
/// line, and the file whose content names the kept folders, by the folder
/// of the workspace. A workspace that keeps nothing, or has no file to name
/// them by, is not in it.
fn workspaces(projects: &[Project]) -> BTreeMap<String, BTreeMap<&'static str, String>> {
    let mut found = BTreeMap::new();
    for project in projects {
        let workspace = &project.workspace;
        let lock = workspace
            .lockfile
            .as_ref()
            .or_else(|| workspace.files.first());
        let (false, Some(lock)) = (workspace.keep.is_empty(), lock) else {
            continue;
        };
        let mut keep = String::new();
        for folder in &workspace.keep {
            let _ = writeln!(keep, "{}", in_workspace(&workspace.path, folder));
        }
        found.insert(
            workspace.path.clone(),
            BTreeMap::from([
                ("keep", keep.trim_end().to_owned()),
                ("lock", in_workspace(&workspace.path, lock)),
            ]),
        );
    }
    found
}

/// `path` from the root of the repository: as it is when it starts at the
/// home folder or the root of the disk, and else from the folder of the
/// workspace.
fn in_workspace(workspace: &str, path: &str) -> String {
    if path.starts_with('~') || path.starts_with('/') || workspace == "." {
        path.to_owned()
    } else {
        format!("{workspace}/{path}")
    }
}

/// `text` as the inside of a single-quoted YAML scalar.
fn quoted(text: &str) -> String {
    text.replace('\'', "''")
}
