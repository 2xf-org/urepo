//! The check workflow.
//!
//! The job `plan` puts back the task results of `main`, and plans the jobs
//! from the JSON of `urepo run --dry-run`: one job for each workspace that
//! has work, on each runner that its tasks name, and one more for each shard
//! of a task that has work. Each job puts back the task results of `main`,
//! and the folders that the language of its workspace keeps. Only a run on
//! `main` saves them, writes the marks, and sets a commit status for each
//! project. The job `result` passes only when every job passed and no task
//! would fail before it runs. A project whose task would fail before it runs
//! gets no job and a failed mark, and the other projects run. GitHub runs
//! at most 256 jobs of one matrix, so above that the plan joins the jobs of
//! several workspaces. A job gets a secret only when a task names it in
//! `secrets`, and GitHub gives none to a pull request from a fork.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::json;
use urepo_api::{Config, ForgeFile, Project};

use crate::fill;

/// The check workflow, with `@RUNNER@`, `@VERSION@`, `@RUN_ON@`,
/// `@RUNNERS@`, `@WORKSPACES@`, `@SECRETS@`, and `@SAVE_BUILDS@` to fill.
const CHECK: &str = include_str!("check.yml");

/// The step of a job that saves its task results under the name of
/// `@PROJECT@`, where the deploy workflow finds the build of the check. A
/// name of a project holds no `@`, so the name of one project never starts
/// the name of another.
const SAVE_BUILD: &str = r"      - uses: actions/cache/save@0057852bfaa89a56745cba8c7296529d2fc39830 # v4.3.0
        if: github.ref == 'refs/heads/main' && matrix.shard == '' && contains(matrix.projects, '@PROJECT@')
        with:
          path: |
            ~/.urepo/cache
            !~/.urepo/cache/machine
          key: urepo-${{ runner.os }}-@PROJECT@@${{ github.sha }}
";

/// The check workflow of a repository with `config` and `projects`.
pub(crate) fn file(config: &Config, projects: &[Project]) -> ForgeFile {
    let runners = runners(projects);
    let run_on = if runners.is_empty() {
        "@RUNNER@"
    } else {
        "${{ matrix.runner }}"
    };
    let mut save_builds = String::new();
    for project in projects.iter().filter(|project| project.deploy.is_some()) {
        save_builds.push_str(&SAVE_BUILD.replace("@PROJECT@", &project.name));
    }
    let mut secrets = String::new();
    for name in secrets_of(projects) {
        let _ = writeln!(secrets, "          {name}: ${{{{ secrets.{name} }}}}");
    }
    let text = CHECK
        .replace("@SECRETS@", &secrets)
        .replace("@RUN_ON@", run_on)
        .replace("@RUNNERS@", &quoted(&json!(runners).to_string()))
        .replace(
            "@WORKSPACES@",
            &quoted(&json!(workspaces(projects)).to_string()),
        )
        .replace("@SAVE_BUILDS@", &save_builds);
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
