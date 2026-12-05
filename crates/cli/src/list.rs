//! `urepo list`: the projects, and the links and tasks of one.

use serde::Serialize;
use urepo_api::{Project, TaskName};
use urepo_core::task::Runner;
use urepo_sys::Sys;

use crate::arguments::Arguments;
use crate::failure::Failure;
use crate::report::{Outcome, Report};
use crate::repository::Repository;
use crate::table::Table;

/// What `urepo list` shows: one row for each project.
#[derive(Serialize)]
struct ListView {
    projects: Vec<ProjectRow>,
}

#[derive(Serialize)]
struct ProjectRow {
    project: String,
    lang: String,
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
pub(crate) async fn list(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    match arguments.words.as_slice() {
        [] => {
            let view = list_view(&repository.projects);
            Ok(if arguments.json {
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
            let view = one_view(sys, &repository, project)?;
            Ok(if arguments.json {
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
                needs: project
                    .needs
                    .iter()
                    .map(|link| link.project.clone())
                    .collect(),
                deploys_with: project.deploy.clone(),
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
fn one_view(sys: &dyn Sys, repository: &Repository, project: &Project) -> Result<OneView, Failure> {
    let runner = Runner::new(
        sys,
        &repository.root,
        repository.cache.clone(),
        &repository.config,
        &repository.projects,
        &repository.files,
    );
    let names: Vec<TaskName> = project
        .tasks
        .iter()
        .map(|task| TaskName::new(&project.name, &task.name))
        .collect();
    let planned = runner.plan(&names)?;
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
        deploys_with: project.deploy.clone(),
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
        let width = needs.first_width().max(tasks.first_width());
        needs.align_first(width);
        tasks.align_first(width);
        out.push('\n');
        out.push_str(&needs.render());
    }
    out.push('\n');
    out.push_str(&tasks.render());
    out
}
