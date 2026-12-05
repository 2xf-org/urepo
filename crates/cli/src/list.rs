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

/// The JSON of `urepo list`.
#[derive(Serialize)]
struct ListView<'view> {
    projects: &'view [Project],
}

/// Runs `urepo list`.
pub(crate) async fn list(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let repository = Repository::open(sys).await?;
    match arguments.words.as_slice() {
        [] if arguments.json => Ok(Report::json(&ListView {
            projects: &repository.projects,
        })),
        [] => Ok(Report::of(projects(&repository.projects))),
        [name] => {
            let project = repository
                .projects
                .iter()
                .find(|project| &project.name == name)
                .ok_or_else(|| {
                    Failure::usage(format!("{name} is not a project\n  fix: urepo list"))
                })?;
            if arguments.json {
                return Ok(Report::json(project));
            }
            one(sys, &repository, project)
        }
        _ => Err(Failure::usage(
            "urepo list takes one project at most\n  fix: urepo list a",
        )),
    }
}

/// One row for each project.
fn projects(projects: &[Project]) -> String {
    let mut table = Table::new(["project", "lang", "needs", "deploys with", "tasks"]);
    for project in projects {
        let needs: Vec<&str> = project
            .needs
            .iter()
            .map(|link| link.project.as_str())
            .collect();
        let tasks: Vec<&str> = project
            .tasks
            .iter()
            .map(|task| task.name.as_str())
            .collect();
        table.push([
            project.name.clone(),
            project.lang.clone(),
            needs.join(" "),
            project.deploy.clone().unwrap_or_default(),
            tasks.join(" "),
        ]);
    }
    table.render()
}

/// Each link and each task of `project`, with where each comes from, and the
/// state of each task.
fn one(sys: &dyn Sys, repository: &Repository, project: &Project) -> Outcome {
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
    let mut heading = Table::default();
    let mut first = vec![project.name.clone(), project.lang.clone()];
    if let Some(deploy) = &project.deploy {
        first.push(format!("deploys with {deploy}"));
    }
    heading.push(first);
    let mut needs = Table::new(["needs", "from"]);
    for link in &project.needs {
        needs.push([link.project.clone(), link.from.clone()]);
    }
    let mut tasks = Table::new(["task", "runs", "from", "state"]);
    for task in &project.tasks {
        let state = planned
            .iter()
            .find(|planned| planned.task.project == project.name && planned.task.task == task.name)
            .and_then(|planned| planned.reason.as_ref())
            .map_or_else(|| "cached".to_owned(), ToString::to_string);
        tasks.push([
            task.name.clone(),
            task.run.join(" && "),
            task.from.clone(),
            state,
        ]);
    }
    let mut out = heading.render();
    if !project.needs.is_empty() {
        let width = needs.first_width().max(tasks.first_width());
        needs.align_first(width);
        tasks.align_first(width);
        out.push('\n');
        out.push_str(&needs.render());
    }
    out.push('\n');
    out.push_str(&tasks.render());
    Ok(Report::of(out))
}
