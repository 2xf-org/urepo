//! The tasks of a project: what its language gives, changed by the file.

use std::collections::BTreeMap;

use urepo_api::{Config, FoundTask, Task, TaskConfig};

use crate::config::FILE;
use crate::project::error::ProjectError;

/// The tasks of the project `name` of the language `lang`, from `found`,
/// then `[lang.<lang>.task]`, then `[project.<name>.task]`. Check tasks come
/// first, in the order of `[check]`, then the others by name.
///
/// A task waits by default for the task of the same name in each project
/// that it needs.
pub(crate) fn tasks(
    config: &Config,
    name: &str,
    lang: &str,
    found: Vec<FoundTask>,
) -> Result<Vec<Task>, ProjectError> {
    let mut tasks: BTreeMap<String, Task> = found
        .into_iter()
        .map(|task| {
            let found = Task {
                after: vec![format!("^{}", task.name)],
                name: task.name.clone(),
                run: task.run,
                outputs: Vec::new(),
                env: Vec::new(),
                secrets: Vec::new(),
                from: task.from,
                unsupported: Vec::new(),
            };
            (task.name, found)
        })
        .collect();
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
                Some(task) => change(task, written),
                None => new_task(task_name, written, &key)?,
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
    Ok(ordered)
}

/// `task`, with each key that `written` sets.
fn change(mut task: Task, written: &TaskConfig) -> Task {
    if let Some(run) = &written.run {
        task.run.clone_from(run);
        task.from = FILE.to_owned();
    }
    if let Some(after) = &written.after {
        task.after.clone_from(after);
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
    task.unsupported.extend(written.unsupported.iter().cloned());
    task
}

/// A task that only the file gives.
fn new_task(name: &str, written: &TaskConfig, key: &str) -> Result<Task, ProjectError> {
    let Some(run) = &written.run else {
        return Err(ProjectError::NoCommand {
            key: key.to_owned(),
        });
    };
    let task = Task {
        name: name.to_owned(),
        run: run.clone(),
        after: vec![format!("^{name}")],
        outputs: Vec::new(),
        env: Vec::new(),
        secrets: Vec::new(),
        from: FILE.to_owned(),
        unsupported: Vec::new(),
    };
    Ok(change(task, written))
}

#[cfg(test)]
mod tests {
    use urepo_api::ProjectConfig;

    use super::*;

    fn found(name: &str, run: &str) -> FoundTask {
        FoundTask {
            name: name.to_owned(),
            run: vec![run.to_owned()],
            from: "python".to_owned(),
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
        assert_eq!(tasks[0].after, ["^build"]);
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
    fn a_new_task_needs_a_command() {
        let mut config = config();
        let mut project = ProjectConfig::default();
        project
            .tasks
            .insert("migrate".to_owned(), TaskConfig::default());
        config.projects.insert("a".to_owned(), project);
        assert_eq!(
            tasks(&config, "a", "python", Vec::new()),
            Err(ProjectError::NoCommand {
                key: "project.a.task.migrate".to_owned()
            })
        );
    }
}
