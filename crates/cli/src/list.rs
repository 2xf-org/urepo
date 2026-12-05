//! `urepo list`: the projects, and the links and tasks of one.

use std::collections::BTreeMap;

use serde::Serialize;
use urepo_api::{Project, TaskName};
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::Failure;
use crate::render::report::{Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;
use urepo_core::config::ConfigError;
use urepo_core::deploy;
use urepo_core::project::{self, ProjectError};
use urepo_core::task::run::Planned;

/// `urepo list`.
pub(crate) const COMMAND: Command = Command {
    name: "list",
    summary: "Show projects and tasks",
    help: HELP,
    options: &[Opt::flag("--json")],
    run: start,
};

/// `urepo list --help`.
const HELP: &str = concat!(
    "Show projects and tasks.\n",
    "\n",
    "Usage: urepo list [project] [options]\n",
    "\n",
    "Arguments:\n",
    "  project   A project, such as a, with each of its links and tasks\n",
    "            A workspace, such as engine, with each of its projects\n",
    "            Nothing, for one row for each project\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

fn start<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(list(sys, arguments))
}

/// What `urepo list` shows: one row for each project, and one for the
/// members of a workspace that are not deployed.
#[derive(Serialize)]
struct ListView {
    projects: Vec<ProjectRow>,
}

#[derive(Serialize)]
struct ProjectRow {
    /// The name of a project, or of a workspace whose members fold into
    /// this row.
    project: String,
    /// The folder of its workspace, from the root, which the check workflow
    /// reads to start one job for each workspace. The text has no column
    /// for it.
    workspace: String,
    lang: String,
    needs: Vec<String>,
    deploy: Option<String>,
    tasks: Vec<String>,
    /// The projects that fold into this row, or none for the row of one
    /// project.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    projects: Vec<String>,
    /// Why the manifest of the project cannot be read, with its fix, or
    /// none when it can. The text prints it on standard error.
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<String>,
}

/// What `urepo list <project>` shows: each link and each task, with where
/// each comes from.
#[derive(Serialize)]
struct OneView {
    project: String,
    lang: String,
    deploy: Option<String>,
    /// Whether the project gets one build for each environment.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    each_environment: bool,
    needs: Vec<NeedRow>,
    tasks: Vec<TaskRow>,
    /// Why the manifest of the project cannot be read, with its fix, or
    /// none when it can. The text prints it on standard error.
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<String>,
}

#[derive(Serialize)]
struct NeedRow {
    project: String,
    from: String,
}

#[derive(Serialize)]
struct TaskRow {
    task: String,
    runs: Vec<String>,
    after: Vec<String>,
    from: String,
    state: String,
}

/// Runs `urepo list`.
async fn list(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    let report = |view: &ListView| {
        if arguments.json() {
            Report::json(view)
        } else {
            let mut report = Report::of(list_text(view));
            for failure in view.projects.iter().filter_map(|row| row.failure.as_ref()) {
                report.err.push_str(failure);
                report.err.push('\n');
            }
            report
        }
    };
    match arguments.words.as_slice() {
        [] => Ok(report(&list_view(
            &repository.config.name,
            &repository.projects,
        ))),
        [name] => {
            let view = list_view(&repository.config.name, &repository.projects);
            if let Some(folded) = view
                .projects
                .iter()
                .find(|row| &row.project == name && !row.projects.is_empty())
            {
                let members: Vec<Project> = repository
                    .projects
                    .iter()
                    .filter(|project| folded.projects.contains(&project.name))
                    .cloned()
                    .collect();
                return Ok(report(&ListView {
                    projects: members.iter().map(row).collect(),
                }));
            }
            let Some(project) = repository
                .projects
                .iter()
                .find(|project| &project.name == name)
            else {
                return Err(unknown(name, &view));
            };
            let view = one_view(sys, &repository, project).await?;
            Ok(if arguments.json() {
                Report::json(&view)
            } else {
                let mut report = Report::of(one_text(&view));
                if let Some(failure) = &view.failure {
                    report.err = format!("{failure}\n");
                }
                report
            })
        }
        _ => Err(Failure::usage(
            "urepo list takes one project at most\n  fix: urepo list a",
        )),
    }
}

/// The failure of `urepo list <name>` when `name` names no row, with the
/// names that are spelled like it.
fn unknown(name: &str, view: &ListView) -> Failure {
    let known: Vec<&str> = view
        .projects
        .iter()
        .map(|row| row.project.as_str())
        .collect();
    let fix = match project::close_names(name, &known).as_slice() {
        [] => "urepo list".to_owned(),
        [one] => format!("urepo list {one}"),
        [first, second, ..] => format!("urepo list {first}, or urepo list {second}"),
    };
    Failure::usage(format!("{name} is not a project\n  fix: {fix}"))
}

/// The row of one project.
fn row(project: &Project) -> ProjectRow {
    ProjectRow {
        project: project.name.clone(),
        workspace: project.workspace.path.clone(),
        lang: project.lang.clone(),
        needs: project
            .needs
            .iter()
            .map(|link| link.project.clone())
            .collect(),
        deploy: project.deploy_extension().map(str::to_owned),
        tasks: project.tasks.iter().map(|task| task.name.clone()).collect(),
        projects: Vec::new(),
        failure: project.failure.as_ref().map(ToString::to_string),
    }
}

/// One row for each project, where the projects of a workspace that are
/// not deployed, and whose manifest can be read, fold into one row when
/// there are two or more of them. The
/// row has the name of the folder of the workspace, or `repository` for
/// the root.
fn list_view(repository: &str, projects: &[Project]) -> ListView {
    let mut members: BTreeMap<&str, Vec<&Project>> = BTreeMap::new();
    let folds = |project: &&Project| project.deploy.is_none() && project.failure.is_none();
    for project in projects.iter().filter(folds) {
        members
            .entry(project.workspace.path.as_str())
            .or_default()
            .push(project);
    }
    members.retain(|_, members| members.len() >= 2);
    let mut rows: Vec<ProjectRow> = projects
        .iter()
        .filter(|project| !folds(project) || !members.contains_key(project.workspace.path.as_str()))
        .map(row)
        .collect();
    for (path, folded) in members {
        let last = path.rsplit('/').next().unwrap_or(path);
        let name = match last {
            "." => repository,
            _ if projects.iter().any(|project| project.name == last) => path,
            _ => last,
        };
        let mut tasks: Vec<String> = Vec::new();
        for project in &folded {
            for task in &project.tasks {
                if !tasks.contains(&task.name) {
                    tasks.push(task.name.clone());
                }
            }
        }
        rows.push(ProjectRow {
            project: name.to_owned(),
            workspace: path.to_owned(),
            lang: folded[0].lang.clone(),
            needs: Vec::new(),
            deploy: None,
            tasks,
            projects: folded.iter().map(|project| project.name.clone()).collect(),
            failure: None,
        });
    }
    rows.sort_by(|left, right| left.project.cmp(&right.project));
    ListView { projects: rows }
}

/// What a folded row counts, such as `crates`, by the language of its
/// projects.
fn members_word(lang: &str) -> &'static str {
    if lang == "rust" { "crates" } else { "packages" }
}

fn list_text(view: &ListView) -> String {
    let mut table = Table::new(["project", "lang", "needs", "deploys with", "tasks"]);
    for row in &view.projects {
        let name = if row.projects.is_empty() {
            row.project.clone()
        } else {
            format!(
                "{} ({} {})",
                row.project,
                row.projects.len(),
                members_word(&row.lang)
            )
        };
        table.push([
            name,
            row.lang.clone(),
            row.needs.join(" "),
            row.deploy.clone().unwrap_or_default(),
            row.tasks.join(" "),
        ]);
    }
    table.render()
}

/// Each link and each task of `project`, with where each comes from, and the
/// state of each task.
async fn one_view(
    sys: &dyn Sys,
    repository: &Repository,
    project: &Project,
) -> Result<OneView, Failure> {
    let names: Vec<TaskName> = project
        .tasks
        .iter()
        .map(|task| TaskName::new(&project.name, &task.name))
        .collect();
    let planned = repository
        .run_with(sys, async |runner| runner.plan(&names).await)
        .await?;
    let tasks = project
        .tasks
        .iter()
        .map(|task| {
            let state = state(planned.iter().find(|planned| {
                planned.task.project == project.name && planned.task.task == task.name
            }));
            TaskRow {
                task: task.name.clone(),
                runs: task.run.clone(),
                after: task.after.clone(),
                from: task.from.clone(),
                state,
            }
        })
        .collect();
    Ok(OneView {
        project: project.name.clone(),
        lang: project.lang.clone(),
        deploy: project.deploy_extension().map(str::to_owned),
        each_environment: deploy::builds_for_each_environment(&repository.config, project),
        needs: project
            .needs
            .iter()
            .map(|link| NeedRow {
                project: link.project.clone(),
                from: link.from.clone(),
            })
            .collect(),
        tasks,
        failure: project.failure.as_ref().map(ToString::to_string),
    })
}

/// The state of a task as `urepo list <project>` shows it: `would fail`
/// when it would fail before it runs, the reason that it would run, or
/// `cached`. A task that the plan does not hold would run.
fn state(planned: Option<&Planned>) -> String {
    match planned {
        Some(planned) if planned.fails.is_some() => "would fail".to_owned(),
        Some(planned) => planned
            .reason
            .as_ref()
            .map_or_else(|| "cached".to_owned(), ToString::to_string),
        None => "would run".to_owned(),
    }
}

fn one_text(view: &OneView) -> String {
    let mut heading = Table::default();
    let mut first = vec![view.project.clone(), view.lang.clone()];
    if let Some(deploy) = &view.deploy {
        if view.each_environment {
            first.push(format!(
                "deploys with {deploy}, one build for each environment"
            ));
        } else {
            first.push(format!("deploys with {deploy}"));
        }
    }
    heading.push(first);
    let mut needs = Table::new(["needs", "from"]);
    for row in &view.needs {
        needs.push([row.project.clone(), row.from.clone()]);
    }
    let mut tasks = Table::new(["task", "runs", "after", "from", "state"]);
    for row in &view.tasks {
        tasks.push([
            row.task.clone(),
            row.runs.join(" && "),
            row.after.join(" "),
            row.from.clone(),
            row.state.clone(),
        ]);
    }
    let mut out = heading.render();
    if !view.needs.is_empty() {
        out.push('\n');
        out.push_str(&needs.render());
    }
    out.push('\n');
    out.push_str(&tasks.render());
    out
}

impl From<ConfigError> for Failure {
    fn from(error: ConfigError) -> Self {
        Self::usage(error.to_string())
    }
}

impl From<ProjectError> for Failure {
    fn from(error: ProjectError) -> Self {
        Self::usage(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use urepo_api::TaskName;

    use super::*;

    #[test]
    fn a_task_that_would_fail_is_never_shown_as_cached() {
        let planned = Planned {
            task: TaskName::new("c", "build"),
            workspace: "c".to_owned(),
            shard: None,
            reason: None,
            fails: Some("c/dist/notes.txt is tracked by git\n  fix: git rm".to_owned()),
        };
        assert_eq!(state(Some(&planned)), "would fail");
        let cached = Planned {
            fails: None,
            ..planned
        };
        assert_eq!(state(Some(&cached)), "cached");
    }

    fn project(name: &str, workspace: &str, deployed: bool) -> Project {
        Project {
            name: name.to_owned(),
            path: format!("{workspace}/{name}"),
            lang: "rust".to_owned(),
            workspace: urepo_api::Workspace {
                path: workspace.to_owned(),
                ..urepo_api::Workspace::default()
            },
            locked: None,
            needs: Vec::new(),
            deploy: deployed.then(|| urepo_api::DeployConfig {
                extension: Some("railway".to_owned()),
                ..urepo_api::DeployConfig::default()
            }),
            tasks: vec![urepo_api::Task::new("test", vec!["t".to_owned()], "rust")],
            services: None,
            tools: Vec::new(),
            failure: None,
        }
    }

    #[test]
    fn the_projects_of_a_workspace_that_are_not_deployed_fold_into_one_row() {
        let projects = [
            project("api", "engine", true),
            project("core", "engine", false),
            project("io", "engine", false),
            project("tool", "tool", false),
        ];
        let view = list_view("acme", &projects);
        assert_eq!(
            list_text(&view),
            list_text(&ListView {
                projects: vec![
                    row(&projects[0]),
                    ProjectRow {
                        project: "engine".to_owned(),
                        workspace: "engine".to_owned(),
                        lang: "rust".to_owned(),
                        needs: Vec::new(),
                        deploy: None,
                        tasks: vec!["test".to_owned()],
                        projects: vec!["core".to_owned(), "io".to_owned()],
                        failure: None,
                    },
                    row(&projects[3]),
                ],
            })
        );
        assert!(list_text(&view).contains("engine (2 crates)   rust"));
        assert_eq!(
            unknown("engin", &view).message,
            "engin is not a project\n  fix: urepo list engine"
        );
        assert_eq!(
            unknown("zzzzzz", &view).message,
            "zzzzzz is not a project\n  fix: urepo list"
        );
    }
}
