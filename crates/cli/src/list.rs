//! `urepo list`: the projects, and the links and tasks of one.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use urepo_api::{Project, TaskName};
use urepo_sys::{BoxFuture, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::failure::Failure;
use crate::render::report::{Outcome, Report};
use crate::render::table::{self, Table};
use crate::repository::Repository;
use urepo_core::config::ConfigError;
use urepo_core::deploy;
use urepo_core::project::{self, ProjectError};
use urepo_core::task::run::{Options, Planned};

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
    /// The deploy extension, as the column `deploys with` shows it.
    #[serde(rename = "deploys_with")]
    deploy: Option<String>,
    tasks: Vec<String>,
    /// The projects that fold into this row, or none for the row of one
    /// project.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    projects: Vec<String>,
    /// The tasks that only some of the projects of a folded row have. The
    /// tasks that all of them have are in `tasks`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    other_tasks: Vec<String>,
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
    /// The deploy extension, as the text `deploys with` shows it.
    #[serde(rename = "deploys_with")]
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
    /// The name of the task in its project, such as `test`. The JSON gives
    /// the name that a person types, such as `a:test`.
    #[serde(skip)]
    task: String,
    #[serde(rename = "task")]
    typed: String,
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
            if let Some(fold) = folds(&repository.config.name, &repository.projects)
                .into_iter()
                .find(|fold| &fold.name == name)
            {
                return Ok(report(&ListView {
                    projects: fold.projects.into_iter().map(row).collect(),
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
        other_tasks: Vec::new(),
        failure: project.failure.as_ref().map(ToString::to_string),
    }
}

/// The projects of one workspace and one language that fold into one row of
/// `urepo list`, and the name of that row.
pub(crate) struct Fold<'projects> {
    /// The name of the row: the last name of the folder of the workspace,
    /// or `repository` for the root. The name ends with `-<lang>` when two
    /// languages have a workspace in that folder, and it is the whole path
    /// when a project has the shorter name.
    pub(crate) name: String,
    /// The folder of the workspace.
    pub(crate) workspace: &'projects str,
    /// The language of its projects.
    pub(crate) lang: &'projects str,
    /// Its projects, by name.
    pub(crate) projects: Vec<&'projects Project>,
}

/// The folds of `projects`: two or more projects of one workspace and one
/// language, that are not deployed and whose manifests can be read.
pub(crate) fn folds<'projects>(
    repository: &str,
    projects: &'projects [Project],
) -> Vec<Fold<'projects>> {
    let mut members: BTreeMap<(&str, &str), Vec<&Project>> = BTreeMap::new();
    for project in projects.iter().filter(|project| folds_in(project)) {
        members
            .entry((project.workspace.path.as_str(), project.lang.as_str()))
            .or_default()
            .push(project);
    }
    members.retain(|_, members| members.len() >= 2);
    let mut languages: BTreeMap<&str, usize> = BTreeMap::new();
    for (workspace, _) in members.keys() {
        *languages.entry(workspace).or_default() += 1;
    }
    members
        .into_iter()
        .map(|((workspace, lang), folded)| {
            let last = match workspace.rsplit('/').next().unwrap_or(workspace) {
                "." => repository,
                last => last,
            };
            let shared = languages[workspace] > 1;
            let mut name = if shared {
                format!("{last}-{lang}")
            } else {
                last.to_owned()
            };
            if projects.iter().any(|project| project.name == name) {
                name = if shared {
                    format!("{workspace}-{lang}")
                } else {
                    workspace.to_owned()
                };
            }
            Fold {
                name,
                workspace,
                lang,
                projects: folded,
            }
        })
        .collect()
}

/// Whether `project` can fold into the row of its workspace.
fn folds_in(project: &Project) -> bool {
    project.deploy.is_none() && project.failure.is_none()
}

/// `words` of a command, where each word that names a folded row, such as
/// `engine` or `engine:test`, stands for each of its projects, such as
/// `core:` and `io:`, or `core:test` and `io:test`. A row name with a task
/// stands for the projects that have that task, or for each of its projects
/// when none has it, so that the error names the task.
pub(crate) fn expand(repository: &str, projects: &[Project], words: &[String]) -> Vec<String> {
    let folds = folds(repository, projects);
    let mut expanded = Vec::with_capacity(words.len());
    for word in words {
        let (target, task) = word.split_once(':').unwrap_or((word, ""));
        let Some(fold) = folds.iter().find(|fold| fold.name == target) else {
            expanded.push(word.clone());
            continue;
        };
        let having: Vec<&&Project> = fold
            .projects
            .iter()
            .filter(|project| task.is_empty() || project.task(task).is_some())
            .collect();
        let members: Vec<&&Project> = if having.is_empty() {
            fold.projects.iter().collect()
        } else {
            having
        };
        expanded.extend(
            members
                .into_iter()
                .map(|project| format!("{}:{task}", project.name)),
        );
    }
    expanded
}

/// One row for each project, where the projects of a fold share one row.
fn list_view(repository: &str, projects: &[Project]) -> ListView {
    let folds = folds(repository, projects);
    let folded: BTreeSet<&str> = folds
        .iter()
        .flat_map(|fold| fold.projects.iter().map(|project| project.name.as_str()))
        .collect();
    let mut rows: Vec<ProjectRow> = projects
        .iter()
        .filter(|project| !folded.contains(project.name.as_str()))
        .map(row)
        .collect();
    for fold in &folds {
        let mut every: Vec<String> = Vec::new();
        for project in &fold.projects {
            for task in &project.tasks {
                if !every.contains(&task.name) {
                    every.push(task.name.clone());
                }
            }
        }
        let (tasks, other_tasks) = every.into_iter().partition(|task| {
            fold.projects
                .iter()
                .all(|project| project.task(task).is_some())
        });
        rows.push(ProjectRow {
            project: fold.name.clone(),
            workspace: fold.workspace.to_owned(),
            lang: fold.lang.to_owned(),
            needs: Vec::new(),
            deploy: None,
            tasks,
            projects: fold
                .projects
                .iter()
                .map(|project| project.name.clone())
                .collect(),
            other_tasks,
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

/// The widest line of `urepo list`, in characters.
const WIDTH: usize = 100;

fn list_text(view: &ListView) -> String {
    let names: Vec<String> = view
        .projects
        .iter()
        .map(|row| {
            if row.projects.is_empty() {
                row.project.clone()
            } else {
                format!(
                    "{} ({} {})",
                    row.project,
                    row.projects.len(),
                    members_word(&row.lang)
                )
            }
        })
        .collect();
    let widest = |header: &str, cells: &mut dyn Iterator<Item = usize>| {
        cells.fold(header.chars().count(), usize::max)
    };
    let fixed = widest(
        "project",
        &mut names.iter().map(|name| name.chars().count()),
    ) + widest("lang", &mut view.projects.iter().map(|row| row.lang.len()))
        + widest(
            "deploys with",
            &mut view
                .projects
                .iter()
                .map(|row| row.deploy.as_deref().map_or(0, str::len)),
        )
        + 4 * table::GAP;
    let natural = |cells: &mut dyn Iterator<Item = (&[String], usize)>, header: &str| {
        widest(
            header,
            &mut cells.map(|(words, more)| fit(words, more, usize::MAX).chars().count()),
        )
    };
    let needs = natural(
        &mut view.projects.iter().map(|row| (row.needs.as_slice(), 0)),
        "needs",
    );
    let tasks = natural(
        &mut view
            .projects
            .iter()
            .map(|row| (row.tasks.as_slice(), row.other_tasks.len())),
        "tasks",
    );
    let (needs_room, tasks_room) = share(WIDTH.saturating_sub(fixed), needs, tasks);
    let mut table = Table::new(["project", "lang", "needs", "deploys with", "tasks"]);
    for (row, name) in view.projects.iter().zip(names) {
        table.push([
            name,
            row.lang.clone(),
            fit(&row.needs, 0, needs_room),
            row.deploy.clone().unwrap_or_default(),
            fit(&row.tasks, row.other_tasks.len(), tasks_room),
        ]);
    }
    table.render()
}

/// How `room` characters split between the column of the links and the
/// column of the tasks, whose cells take `needs` and `tasks` characters when
/// they show every name. A column that fits in half of the room keeps what
/// it takes, and the other column gets the rest.
fn share(room: usize, needs: usize, tasks: usize) -> (usize, usize) {
    let half = room / 2;
    if needs + tasks <= room {
        (needs, tasks)
    } else if needs <= half {
        (needs, room - needs)
    } else if tasks <= half {
        (room - tasks, tasks)
    } else {
        (room - half, half)
    }
}

/// `words` in at most `room` characters, in their order, with ` +N` at the
/// end for the `N` names that do not fit and for `more`. The shortest names
/// are the ones that it shows.
fn fit(words: &[String], more: usize, room: usize) -> String {
    let mut by_length: Vec<usize> = (0..words.len()).collect();
    by_length.sort_by_key(|index| words[*index].chars().count());
    let width = |shown: usize, length: usize| {
        let hidden = words.len() - shown + more;
        let suffix = match (hidden, shown) {
            (0, _) => 0,
            (_, 0) => format!("+{hidden}").len(),
            _ => format!(" +{hidden}").len(),
        };
        length + suffix
    };
    let mut shown = 0;
    let mut length = 0;
    for index in &by_length {
        let next = length + usize::from(shown > 0) + words[*index].chars().count();
        if width(shown + 1, next) > room {
            break;
        }
        shown += 1;
        length = next;
    }
    let mut kept: Vec<usize> = by_length[..shown].to_vec();
    kept.sort_unstable();
    let mut text: Vec<String> = kept.into_iter().map(|index| words[index].clone()).collect();
    let hidden = words.len() - shown + more;
    if hidden > 0 {
        text.push(format!("+{hidden}"));
    }
    text.join(" ")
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
        .run_with(sys, async |runner| {
            runner.plan(&names, &Options::default()).await
        })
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
                typed: format!("{}:{}", project.name, task.name),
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
                        other_tasks: Vec::new(),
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

    #[test]
    fn two_languages_in_one_folder_are_two_rows_each_with_its_language() {
        let mut projects = vec![
            project("core", "engine", false),
            project("io", "engine", false),
            project("bind", "engine", false),
            project("stats", "engine", false),
        ];
        for python in &mut projects[2..] {
            python.lang = "python".to_owned();
        }
        let text = list_text(&list_view("acme", &projects));
        assert!(
            text.contains("engine-python (2 packages)   python"),
            "{text}"
        );
        assert!(text.contains("engine-rust (2 crates)       rust"), "{text}");
        let words = |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        assert_eq!(
            expand(
                "acme",
                &projects,
                &words("engine-rust engine-python:test a:test")
            ),
            words("core: io: bind:test stats:test a:test")
        );
    }

    #[test]
    fn a_cell_shows_the_shortest_names_that_fit_in_their_order_and_counts_the_rest() {
        let words: Vec<String> = ["build", "test", "lint", "format", "e2e-chromium", "dev"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(
            fit(&words, 0, 100),
            "build test lint format e2e-chromium dev"
        );
        assert_eq!(fit(&words, 0, 20), "test lint dev +3");
        assert_eq!(fit(&words, 2, 20), "test lint dev +5");
        assert_eq!(fit(&words, 0, 2), "+6");
        assert_eq!(fit(&[], 0, 10), "");
    }

    #[test]
    fn no_line_of_the_list_is_wider_than_the_terminal() {
        let mut projects: Vec<Project> = (0..40)
            .map(|index| project(&format!("crate-{index}"), &format!("w{index}"), true))
            .collect();
        for project in &mut projects {
            for index in 0..30 {
                project.tasks.push(urepo_api::Task::new(
                    format!("task-number-{index}"),
                    vec!["t".to_owned()],
                    "rust",
                ));
                project.needs.push(urepo_api::Link {
                    project: format!("needed-project-{index}"),
                    from: "urepo.toml".to_owned(),
                    only_tests: false,
                });
            }
        }
        let text = list_text(&list_view("acme", &projects));
        let widest = text.lines().map(|line| line.chars().count()).max();
        assert!(widest <= Some(WIDTH), "{text}");
        assert!(text.contains(" +"), "{text}");
    }
}
