//! `urepo check`: check that the file, the projects, and the workflows of
//! the forge agree. It reads only the repository: it runs no task, asks no
//! host, and writes nothing.

use serde::Serialize;
use std::path::Path;

use urepo_api::{Config, ExtensionError, Extensions, FILE, Project};
use urepo_core::config::{self, ConfigError};
use urepo_core::project::{self, ProjectError};
use urepo_core::tool::Lock;
use urepo_core::tool::lock::LOCK;
use urepo_core::{extension, git};
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::extensions;
use crate::failure::{FAILED, Failure};
use crate::render::report::{Outcome, Report};
use crate::repository;

/// `urepo check`.
pub(crate) const COMMAND: Command = Command {
    name: "check",
    summary: "Check that the file, the lock, and the workflows agree",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo check --help`.
const HELP: &str = concat!(
    "Check that the file, the lock, and the workflows agree.\n",
    "\n",
    "Usage: urepo check [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

/// What `urepo check` shows: each problem, with its fix.
#[derive(Serialize)]
struct CheckView {
    problems: Vec<ProblemRow>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct ProblemRow {
    /// The file that has the problem, from the root.
    file: String,
    /// Its line, from 1, or `None` when the problem has no line.
    line: Option<usize>,
    /// What is wrong.
    problem: String,
    /// What corrects it.
    fix: String,
}

fn run<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(check(sys, arguments))
}

/// Runs `urepo check`.
async fn check(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let view = CheckView {
        problems: problems(sys).await?,
    };
    let mut report = if arguments.json() {
        Report::json(&view)
    } else {
        Report::of(text(&view))
    };
    if !view.problems.is_empty() {
        report.status = FAILED;
    }
    Ok(report)
}

/// The problems of the repository that holds the folder of the command.
async fn problems(sys: &dyn Sys) -> Result<Vec<ProblemRow>, Failure> {
    let started = sys.current_folder()?;
    let top = git::Repository::top(sys, &started).await.map_err(|_| {
        Failure::usage(
            "this folder is not in a git repository\n  fix: cd into the repository, or git init",
        )
    })?;
    let root = repository::root(sys, &started, &top)?;
    let shipped = extensions::shipped(&root);
    let config = match config::read(sys, &root, &extensions::known_to(&shipped)) {
        Ok(config) => config,
        Err(ConfigError::Problems { problems }) => {
            return Ok(problems
                .into_iter()
                .map(|problem| ProblemRow {
                    file: FILE.to_owned(),
                    line: problem.line,
                    problem: problem.message,
                    fix: problem.fix,
                })
                .collect());
        }
        Err(error) => return Err(error.into()),
    };
    let mut problems = Vec::new();
    problems.extend(lock_behind(sys, &root, &config));
    problems.extend(one_archive(sys, &root, &config));
    let files = git::Repository::new(sys, root.clone()).files().await?;
    let pinned = repository::pinned_programs(sys, &root, &config, &shipped)?;
    let extensions = match extension::load(sys, &root, &files, &config, shipped, &pinned) {
        Ok(extensions) => extensions,
        Err(error) => {
            problems.insert(0, said(FILE, None, &error.to_string()));
            return Ok(problems);
        }
    };
    let projects = match project::find(sys, &root, &config, &extensions.languages, &files).await {
        Ok(projects) => projects,
        Err(error) => {
            problems.insert(0, project_problem(error));
            match project::find(
                sys,
                &root,
                &without_links(&config),
                &extensions.languages,
                &files,
            )
            .await
            {
                Ok(projects) => projects,
                Err(_) => return Ok(problems),
            }
        }
    };
    if let Err(error) = config::check_files(&files, &projects) {
        let path = match &error {
            ConfigError::Nested { path, .. } => path.clone(),
            _ => FILE.to_owned(),
        };
        problems.insert(0, said(&path, None, &error.to_string()));
        return Ok(problems);
    }
    problems.extend(workflows_behind(
        sys,
        &root,
        &config,
        &projects,
        &extensions,
    )?);
    Ok(problems)
}

/// A problem for each workflow that `urepo init` would write in another
/// way.
fn workflows_behind(
    sys: &dyn Sys,
    root: &Path,
    config: &Config,
    projects: &[Project],
    extensions: &Extensions,
) -> Result<Vec<ProblemRow>, Failure> {
    let projects = extensions::with_deploy_secrets(projects, extensions);
    let mut problems = Vec::new();
    let written = extensions
        .forge
        .checks(sys, config, &projects)
        .map_err(|error: ExtensionError| Failure::failed(error.to_string()))?;
    for path in crate::init::left_over(sys, &root, &written)? {
        problems.push(ProblemRow {
            problem: format!("{path} is a workflow that {FILE} no longer needs"),
            file: path,
            line: None,
            fix: "urepo init".to_owned(),
        });
    }
    for file in written {
        let now = sys.read(&root.join(&file.path)).ok();
        if now.as_deref() != Some(file.text.as_bytes()) {
            let problem = if now.is_some() {
                format!("{} is behind {FILE}", file.path)
            } else {
                format!("{} is missing", file.path)
            };
            problems.push(ProblemRow {
                file: file.path,
                line: None,
                problem,
                fix: "urepo init".to_owned(),
            });
        }
    }
    Ok(problems)
}

/// A problem of the projects.
fn project_problem(error: ProjectError) -> ProblemRow {
    match error {
        ProjectError::File { line, message, fix } => ProblemRow {
            file: FILE.to_owned(),
            line,
            problem: message,
            fix,
        },
        error => said(FILE, None, &error.to_string()),
    }
}

/// `config` with no link of its own, so that urepo finds the projects that
/// the workflows follow when a link of the file breaks a rule. The workflows
/// do not read links.
fn without_links(config: &Config) -> Config {
    let mut config = config.clone();
    for project in config.projects.values_mut() {
        project.needs.clear();
        project.without.clear();
    }
    config
}

/// The problem of a lock that does not hold each pin of `config`.
fn lock_behind(sys: &dyn Sys, root: &Path, config: &Config) -> Option<ProblemRow> {
    let behind = match Lock::read(sys, root) {
        Ok(lock) => lock.behind(config, sys.platform()),
        Err(error) => return Some(said(LOCK, None, &error.to_string())),
    };
    let verb = match behind.len() {
        0 => return None,
        1 => "is",
        _ => "are",
    };
    Some(ProblemRow {
        file: LOCK.to_owned(),
        line: None,
        problem: format!(
            "{LOCK} is behind {FILE}: {} {verb} not in it",
            behind.join(", ")
        ),
        fix: "urepo install".to_owned(),
    })
}

/// The problem of each `[tool.<name>]` whose one archive the lock holds for
/// more than one platform, so that each of them runs the same file.
fn one_archive(sys: &dyn Sys, root: &Path, config: &Config) -> Vec<ProblemRow> {
    let Ok(lock) = Lock::read(sys, root) else {
        return Vec::new();
    };
    lock.one_archive_for_many(config)
        .into_iter()
        .map(|(tool, platforms)| ProblemRow {
            file: FILE.to_owned(),
            line: None,
            problem: format!(
                "[tool.{tool}] has one archive, and {LOCK} holds it for {}",
                platforms.join(" and ")
            ),
            fix: format!(
                "write {{target}} in url of [tool.{tool}], with targets when the tool names its platforms in its own words"
            ),
        })
        .collect()
}

/// A problem of `file` from an error that says what is wrong, and its fix
/// on a `fix:` line.
fn said(file: &str, line: Option<usize>, error: &str) -> ProblemRow {
    let (problem, fix) = error.split_once("\n  fix: ").unwrap_or((error, ""));
    ProblemRow {
        file: file.to_owned(),
        line,
        problem: problem.to_owned(),
        fix: fix.to_owned(),
    }
}

/// Each problem with its fix below it, or `ok`.
fn text(view: &CheckView) -> String {
    if view.problems.is_empty() {
        return "ok\n".to_owned();
    }
    let mut text = String::new();
    for row in &view.problems {
        match row.line {
            Some(line) => text.push_str(&format!("{}:{line}: {}\n", row.file, row.problem)),
            None => text.push_str(&format!("{}\n", row.problem)),
        }
        text.push_str(&format!("  fix: {}\n", row.fix));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_problem_shows_its_line_and_its_fix() {
        let view = CheckView {
            problems: vec![
                ProblemRow {
                    file: FILE.to_owned(),
                    line: Some(15),
                    problem: "project.a.needs names e, which is not a project".to_owned(),
                    fix: "remove \"e\" from project.a.needs".to_owned(),
                },
                said(
                    ".github/workflows/deploy.yml",
                    None,
                    ".github/workflows/deploy.yml is behind urepo.toml\n  fix: urepo init",
                ),
            ],
        };
        assert_eq!(
            text(&view),
            "urepo.toml:15: project.a.needs names e, which is not a project\n  fix: remove \"e\" from project.a.needs\n.github/workflows/deploy.yml is behind urepo.toml\n  fix: urepo init\n"
        );
        assert_eq!(
            text(&CheckView {
                problems: Vec::new()
            }),
            "ok\n"
        );
    }
}
