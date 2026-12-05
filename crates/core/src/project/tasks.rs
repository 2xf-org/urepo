//! The tasks of a project: what its language gives, changed by the file.

use std::collections::BTreeMap;

use urepo_api::path::{inside, stays_below};
use urepo_api::{Config, FILE, FoundTask, Task, TaskConfig};

use crate::project::error::ProjectError;

/// Why the tasks of a project cannot be joined with the file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// A task of the file is wrong.
    Project(ProjectError),
    /// A language gives a task an output that is not below the folder of
    /// the project.
    Output {
        /// The name of the task.
        task: String,
        /// The output as the language gives it.
        output: String,
    },
}

/// The tasks of the project `name` of the language `lang`, from `found`,
/// then `[lang.<lang>.task]`, then `[project.<name>.task]`. Check tasks come
/// first, in the order of `[check]`, then the others by name.
///
/// The core adds no `after`: a task waits only for what its language or the
/// file says. A task reads the tools that its language names, or every
/// pinned tool when the file gives its command.
pub(crate) fn tasks(
    config: &Config,
    name: &str,
    lang: &str,
    found: Vec<FoundTask>,
) -> Result<Vec<Task>, Error> {
    let mut tasks: BTreeMap<String, Task> = BTreeMap::new();
    for found in found {
        if let Some(output) = found.outputs.iter().find(|output| !stays_below(output)) {
            return Err(Error::Output {
                task: found.name,
                output: output.clone(),
            });
        }
        let mut task = Task::new(found.name.clone(), found.run, found.from);
        task.after = found.after;
        task.outputs = found.outputs;
        task.tools = found.tools;
        task.together = found.together;
        tasks.insert(found.name, task);
    }
    let layers = [
        (
            format!("lang.{lang}.task"),
            config.languages.get(lang).map(|language| &language.tasks),
        ),
        (
            format!("project.{name}.task"),
            config.projects.get(name).map(|project| &project.tasks),
        ),
    ];
    for (key, layer) in layers {
        for (task_name, written) in layer.into_iter().flatten() {
            let key = format!("{key}.{task_name}");
            let task = match tasks.remove(task_name) {
                Some(task) => change(config, task, written),
                None => new_task(config, task_name, written, &key).map_err(Error::Project)?,
            };
            tasks.insert(task_name.clone(), task);
        }
    }
    let mut ordered: Vec<Task> = Vec::with_capacity(tasks.len());
    for check in &config.check {
        if let Some(task) = tasks.remove(check) {
            ordered.push(task);
        }
    }
    ordered.extend(tasks.into_values());
    overlapping(name, &ordered).map_err(Error::Project)?;
    Ok(ordered)
}

/// Refuses two tasks of the project `name` whose outputs are one path, or
/// one inside the other. A restore of one would replace the files of the
/// other.
fn overlapping(name: &str, tasks: &[Task]) -> Result<(), ProjectError> {
    let outputs: Vec<(&str, String)> = tasks
        .iter()
        .flat_map(|task| {
            task.outputs
                .iter()
                .map(move |output| (task.name.as_str(), plain(output)))
        })
        .collect();
    for (index, (first, first_output)) in outputs.iter().enumerate() {
        for (second, second_output) in &outputs[index + 1..] {
            if first != second
                && (inside(first_output, second_output) || inside(second_output, first_output))
            {
                return Err(ProjectError::SharedOutput {
                    project: name.to_owned(),
                    first: (*first).to_owned(),
                    first_output: first_output.clone(),
                    second: (*second).to_owned(),
                    second_output: second_output.clone(),
                });
            }
        }
    }
    Ok(())
}

/// `output` with no `.` names and no `/` at its ends, so that two ways to
/// write one path compare equal.
fn plain(output: &str) -> String {
    output
        .split(['/', '\\'])
        .filter(|name| !name.is_empty() && *name != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// `task`, with each key that `written` sets. A task that the file changes
/// comes from the file, and one whose command it gives reads every pinned
/// tool.
fn change(config: &Config, mut task: Task, written: &TaskConfig) -> Task {
    task.from = FILE.to_owned();
    if let Some(run) = &written.run {
        task.run.clone_from(run);
        task.tools = config.tools.iter().map(|tool| tool.name.clone()).collect();
    }
    if let Some(after) = &written.after {
        task.after.clone_from(after);
    }
    if let Some(inputs) = &written.inputs {
        task.inputs.clone_from(inputs);
    }
    if let Some(outputs) = &written.outputs {
        task.outputs.clone_from(outputs);
    }
    if let Some(env) = &written.env {
        task.env.clone_from(env);
    }
    if let Some(secrets) = &written.secrets {
        task.secrets.clone_from(secrets);
    }
    if let Some(services) = written.services {
        task.services = services;
    }
    if let Some(shards) = written.shards {
        task.shards = shards;
    }
    if let Some(retries) = written.retries {
        task.retries = retries;
    }
    if written.runner.is_some() {
        task.runner.clone_from(&written.runner);
    }
    task
}

/// A task that only the file gives.
fn new_task(
    config: &Config,
    name: &str,
    written: &TaskConfig,
    key: &str,
) -> Result<Task, ProjectError> {
    let Some(run) = &written.run else {
        return Err(ProjectError::NoCommand {
            key: key.to_owned(),
        });
    };
    let task = Task::new(name, run.clone(), FILE);
    Ok(change(config, task, written))
}

#[cfg(test)]
mod tests {
    use urepo_api::ProjectConfig;

    use super::*;

    fn found(name: &str, run: &str) -> FoundTask {
        FoundTask {
            name: name.to_owned(),
            run: vec![run.to_owned()],
            after: if name == "build" {
                vec!["^build".to_owned()]
            } else {
                Vec::new()
            },
            outputs: Vec::new(),
            from: "python".to_owned(),
            tools: Vec::new(),
            together: None,
        }
    }

    fn config() -> Config {
        Config {
            check: ["build", "test", "lint"].map(str::to_owned).to_vec(),
            ..Config::default()
        }
    }

    #[test]
    fn check_tasks_come_first_in_their_order() {
        let tasks = tasks(
            &config(),
            "c",
            "js",
            vec![
                found("dev", "npm run dev"),
                found("lint", "npm run lint"),
                found("build", "npm run build"),
            ],
        )
        .unwrap();
        let names: Vec<&str> = tasks.iter().map(|task| task.name.as_str()).collect();
        assert_eq!(names, ["build", "lint", "dev"]);
    }

    #[test]
    fn a_task_waits_only_for_what_its_language_or_the_file_says() {
        let mut config = config();
        let mut project = ProjectConfig::default();
        project.tasks.insert(
            "migrate".to_owned(),
            TaskConfig {
                run: Some(vec!["uv run alembic upgrade head".to_owned()]),
                ..TaskConfig::default()
            },
        );
        project.tasks.insert(
            "lint".to_owned(),
            TaskConfig {
                after: Some(vec!["build".to_owned()]),
                ..TaskConfig::default()
            },
        );
        config.projects.insert("c".to_owned(), project);
        let tasks = tasks(
            &config,
            "c",
            "js",
            vec![
                found("build", "npm run build"),
                found("lint", "npm run lint"),
                found("dev", "npm run dev"),
            ],
        )
        .unwrap();
        let after: Vec<(&str, &[String], &str)> = tasks
            .iter()
            .map(|task| {
                (
                    task.name.as_str(),
                    task.after.as_slice(),
                    task.from.as_str(),
                )
            })
            .collect();
        assert_eq!(
            after,
            [
                ("build", &["^build".to_owned()][..], "python"),
                ("lint", &["build".to_owned()][..], "urepo.toml"),
                ("dev", &[][..], "python"),
                ("migrate", &[][..], "urepo.toml"),
            ]
        );
    }

    #[test]
    fn the_file_changes_the_command_and_says_so() {
        let mut config = config();
        let mut project = ProjectConfig::default();
        project.tasks.insert(
            "test".to_owned(),
            TaskConfig {
                run: Some(vec!["uv run --locked pytest -q".to_owned()]),
                ..TaskConfig::default()
            },
        );
        project.tasks.insert(
            "migrate".to_owned(),
            TaskConfig {
                run: Some(vec!["uv run alembic upgrade head".to_owned()]),
                ..TaskConfig::default()
            },
        );
        config.projects.insert("a".to_owned(), project);
        let tasks = tasks(
            &config,
            "a",
            "python",
            vec![found("test", "uv run --locked pytest")],
        )
        .unwrap();
        assert_eq!(tasks[0].run, ["uv run --locked pytest -q"]);
        assert_eq!(tasks[0].from, "urepo.toml");
        assert_eq!(tasks[1].name, "migrate");
    }

    #[test]
    fn two_tasks_cannot_write_one_output_or_one_inside_the_other() {
        let with_outputs = |name: &str, outputs: &[&str]| FoundTask {
            outputs: outputs.iter().map(|output| (*output).to_owned()).collect(),
            ..found(name, "gen")
        };
        for (one, two) in [("gen", "./gen/"), ("gen", "gen/sub"), ("gen/sub", "gen")] {
            let error = tasks(
                &config(),
                "c",
                "js",
                vec![
                    with_outputs("one", &["dist", one]),
                    with_outputs("two", &[two]),
                ],
            )
            .unwrap_err();
            let Error::Project(error) = error else {
                panic!("{error:?}");
            };
            assert_eq!(
                error.to_string(),
                format!(
                    "c:one writes {} and c:two writes {}, so one holds the other\n  fix: give c:one and c:two outputs that do not hold each other, in [project.c.task] of urepo.toml",
                    plain(one),
                    plain(two)
                )
            );
        }
        assert!(
            tasks(
                &config(),
                "c",
                "js",
                vec![
                    with_outputs("one", &["gen"]),
                    with_outputs("two", &["general"])
                ],
            )
            .is_ok()
        );
    }

    #[test]
    fn a_new_task_needs_a_command() {
        let mut config = config();
        let mut project = ProjectConfig::default();
        project
            .tasks
            .insert("migrate".to_owned(), TaskConfig::default());
        config.projects.insert("a".to_owned(), project);
        assert_eq!(
            tasks(&config, "a", "python", Vec::new()),
            Err(Error::Project(ProjectError::NoCommand {
                key: "project.a.task.migrate".to_owned()
            }))
        );
    }
}
