//! `urepo list`: the projects, and the links and tasks of one.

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
use urepo_core::project::ProjectError;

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

/// What `urepo list` shows: one row for each project.
#[derive(Serialize)]
struct ListView {
    projects: Vec<ProjectRow>,
}

#[derive(Serialize)]
struct ProjectRow {
    project: String,
    lang: String,
    /// The folder of its workspace, from the root, which the check workflow
    /// reads to start one job for each workspace. The text has no column
    /// for it.
    workspace: String,
    needs: Vec<String>,
    deploys_with: Option<String>,
    tasks: Vec<String>,
}

/// What `urepo list <project>` shows: each link and each task, with where
/// each comes from.
#[derive(Serialize)]
struct OneView {
    project: String,
    lang: String,
    deploys_with: Option<String>,
    needs: Vec<NeedRow>,
    tasks: Vec<TaskRow>,
}

#[derive(Serialize)]
struct NeedRow {
    needs: String,
    from: String,
}

#[derive(Serialize)]
struct TaskRow {
    task: String,
    runs: String,
    after: Vec<String>,
    from: String,
    state: String,
}

/// Runs `urepo list`.
async fn list(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    match arguments.words.as_slice() {
        [] => {
            let view = list_view(&repository.projects);
            Ok(if arguments.json() {
                Report::json(&view)
            } else {
                Report::of(list_text(&view))
            })
        }
        [name] => {
            let project = repository
                .projects
                .iter()
                .find(|project| &project.name == name)
                .ok_or_else(|| {
                    Failure::usage(format!("{name} is not a project\n  fix: urepo list"))
                })?;
            let view = one_view(sys, &repository, project).await?;
            Ok(if arguments.json() {
                Report::json(&view)
            } else {
                Report::of(one_text(&view))
            })
        }
        _ => Err(Failure::usage(
            "urepo list takes one project at most\n  fix: urepo list a",
        )),
    }
}

fn list_view(projects: &[Project]) -> ListView {
    ListView {
        projects: projects
            .iter()
            .map(|project| ProjectRow {
                project: project.name.clone(),
                lang: project.lang.clone(),
                workspace: project.workspace.path.clone(),
                needs: project
                    .needs
                    .iter()
                    .map(|link| link.project.clone())
                    .collect(),
                deploys_with: project.deploy_extension().map(str::to_owned),
                tasks: project.tasks.iter().map(|task| task.name.clone()).collect(),
            })
            .collect(),
    }
}

fn list_text(view: &ListView) -> String {
    let mut table = Table::new(["project", "lang", "needs", "deploys with", "tasks"]);
    for row in &view.projects {
        table.push([
            row.project.clone(),
            row.lang.clone(),
            row.needs.join(" "),
            row.deploys_with.clone().unwrap_or_default(),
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
            let state = planned
                .iter()
                .find(|planned| {
                    planned.task.project == project.name && planned.task.task == task.name
                })
                .and_then(|planned| planned.reason.as_ref())
                .map_or_else(|| "cached".to_owned(), ToString::to_string);
            TaskRow {
                task: task.name.clone(),
                runs: task.run.join(" && "),
                after: task.after.clone(),
                from: task.from.clone(),
                state,
            }
        })
        .collect();
    Ok(OneView {
        project: project.name.clone(),
        lang: project.lang.clone(),
        deploys_with: project.deploy_extension().map(str::to_owned),
        needs: project
            .needs
            .iter()
            .map(|link| NeedRow {
                needs: link.project.clone(),
                from: link.from.clone(),
            })
            .collect(),
        tasks,
    })
}

fn one_text(view: &OneView) -> String {
    let mut heading = Table::default();
    let mut first = vec![view.project.clone(), view.lang.clone()];
    if let Some(deploy) = &view.deploys_with {
        first.push(format!("deploys with {deploy}"));
    }
    heading.push(first);
    let mut needs = Table::new(["needs", "from"]);
    for row in &view.needs {
        needs.push([row.needs.clone(), row.from.clone()]);
    }
    let mut tasks = Table::new(["task", "runs", "after", "from", "state"]);
    for row in &view.tasks {
        tasks.push([
            row.task.clone(),
            row.runs.clone(),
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
