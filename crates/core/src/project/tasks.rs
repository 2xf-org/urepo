//! The tasks of a project: what its language gives, changed by the file.

use std::collections::BTreeMap;

use urepo_api::path::join;
use urepo_api::{Config, ExtensionError, FILE, FoundTask, Project, Task, TaskConfig};

use crate::output::{self, Against, Refusal};
use crate::project::error::ProjectError;

/// The tasks of the project `name` of the language `lang`, from `found`,
/// then `[lang.<lang>.task]`, then `[project.<name>.task]`. Check tasks come
/// first, in the order of `[check]`, then the others by name.
///
/// The core adds no `after`: a task waits only for what its language or the
/// file says. A task reads the tools that its language names, or every
/// tool that `[tools]` or its project pins when the file gives its command.
pub(crate) fn tasks(
    config: &Config,
    name: &str,
    lang: &str,
    found: Vec<FoundTask>,
) -> Result<Vec<Task>, ProjectError> {
    let mut tasks: BTreeMap<String, Task> = BTreeMap::new();
    for found in found {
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
                Some(task) => change(config, name, task, written),
                None => new_task(config, name, task_name, written, &key)?,
            };
            tasks.insert(task_name.clone(), task);
        }
    }
    for removed in config
        .projects
        .get(name)
        .map(|project| project.removed.as_slice())
        .unwrap_or_default()
    {
        if tasks.remove(removed).is_none() {
            let table = format!("project.{name}.task");
            return Err(ProjectError::File {
                line: config.line(&format!("{table}.{removed}")),
                message: format!(
                    "{table}.{removed} = false removes {removed}, and {name} has no task {removed}"
                ),
                fix: format!("remove {removed} = false from [{table}]"),
            });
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

/// Puts each output of each task of `projects` in its normal form, and
/// refuses an output that breaks the rule of outputs against the folders of
/// the projects and the files that their languages read, and two tasks of one project whose outputs are one path,
/// or one inside the other. A restore of one would replace the files of the
/// other.
pub(crate) fn outputs(projects: &mut [Project]) -> Result<(), ProjectError> {
    let paths: Vec<String> = projects
        .iter()
        .map(|project| project.path.clone())
        .collect();
    let folders: Vec<&str> = paths.iter().map(String::as_str).collect();
    let read: Vec<String> = projects
        .iter()
        .flat_map(|project| {
            let workspace = &project.workspace;
            let files = workspace
                .files
                .iter()
                .map(|file| join(&workspace.path, file));
            let stub = workspace.stub.iter().map(|file| join(&project.path, file));
            files.chain(stub).collect::<Vec<_>>()
        })
        .collect();
    let against = Against {
        folders: &folders,
        read: &read,
        ..Against::default()
    };
    for project in projects.iter_mut() {
        for task in &mut project.tasks {
            let mut normal = Vec::with_capacity(task.outputs.len());
            for written in &task.outputs {
                let name = format!("{}:{}", project.name, task.name);
                match output::check(&against, &project.path, written) {
                    Ok(output) => normal.push(output),
                    Err(Refusal::NotInside) if task.from != FILE => {
                        return Err(ProjectError::Language {
                            lang: project.lang.clone(),
                            source: ExtensionError::new(format!(
                                "it gives {name} the output {written:?}, which is not below the folder of {project}\n  fix: set outputs of {name} in [project.{project}.task.{task}] of urepo.toml",
                                project = project.name,
                                task = task.name,
                            )),
                        });
                    }
                    Err(refusal) => {
                        return Err(ProjectError::Output {
                            message: refusal.explain(&name, written),
                        });
                    }
                }
            }
            task.outputs = normal;
        }
        overlapping(&project.name, &project.tasks)?;
    }
    Ok(())
}

/// Refuses two tasks of the project `name` whose outputs are one path, or
/// one inside the other, with no regard to case.
fn overlapping(name: &str, tasks: &[Task]) -> Result<(), ProjectError> {
    let outputs: Vec<(&str, &str)> = tasks
        .iter()
        .flat_map(|task| {
            task.outputs
                .iter()
                .map(move |output| (task.name.as_str(), output.as_str()))
        })
        .collect();
    for (index, (first, first_output)) in outputs.iter().enumerate() {
        for (second, second_output) in &outputs[index + 1..] {
            if first != second
                && (output::holds(first_output, second_output)
                    || output::holds(second_output, first_output))
            {
                return Err(ProjectError::SharedOutput {
                    project: name.to_owned(),
                    first: (*first).to_owned(),
                    first_output: (*first_output).to_owned(),
                    second: (*second).to_owned(),
                    second_output: (*second_output).to_owned(),
                });
            }
        }
    }
    Ok(())
}

/// `task` of the project `name`, with each key that `written` sets. A task
/// that the file changes comes from the file, and runs its own command:
/// only a task that is exactly what its language gave runs in one process
/// with others. One whose command the file gives reads every tool that
/// `[tools]` or its project pins.
fn change(config: &Config, name: &str, mut task: Task, written: &TaskConfig) -> Task {
    task.from = FILE.to_owned();
    task.together = None;
    if let Some(run) = &written.run {
        task.run.clone_from(run);
        let own = config
            .projects
            .get(name)
            .map(|project| project.tools.as_slice())
            .unwrap_or_default();
        task.tools = config.tools.iter().map(|tool| tool.name.clone()).collect();
        for tool in own {
            if !task.tools.contains(&tool.name) {
                task.tools.push(tool.name.clone());
            }
        }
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
    project: &str,
    name: &str,
    written: &TaskConfig,
    key: &str,
) -> Result<Task, ProjectError> {
    let Some(run) = &written.run else {
        return Err(ProjectError::File {
            line: config.line(key),
            message: format!("{key} has no command"),
            fix: format!("add run = \"<command>\" to [{key}]"),
        });
    };
    let task = Task::new(name, run.clone(), FILE);
    Ok(change(config, project, task, written))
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

    /// The projects `c`, and `sub` in the folder `c/sub`, with the tasks
    /// of `c` that write `outputs`.
    fn projects(outputs: &[(&str, &[&str])]) -> Vec<Project> {
        let project = |name: &str, path: &str, tasks: Vec<Task>| Project {
            name: name.to_owned(),
            path: path.to_owned(),
            lang: "js".to_owned(),
            workspace: urepo_api::Workspace::default(),
            locked: None,
            needs: Vec::new(),
            deploy: None,
            tasks,
            services: None,
            tools: Vec::new(),
            failure: None,
        };
        let tasks = outputs
            .iter()
            .map(|(name, outputs)| {
                let mut task = Task::new(*name, vec!["gen".to_owned()], FILE);
                task.outputs = outputs.iter().map(|output| (*output).to_owned()).collect();
                task
            })
            .collect();
        vec![
            project("c", "c", tasks),
            project("sub", "c/sub", Vec::new()),
        ]
    }

    #[test]
    fn two_tasks_cannot_write_one_output_or_one_inside_the_other() {
        let pairs = [
            ("gen", "./gen/", "gen"),
            ("gen", "gen/sub", "gen/sub"),
            ("gen/sub", "gen", "gen"),
            ("gen", "Gen", "Gen"),
        ];
        for (one, two, shown) in pairs {
            let mut found = projects(&[("one", &["dist", one]), ("two", &[two])]);
            let error = outputs(&mut found).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "c:one writes {} and c:two writes {shown}, so one holds the other\n  fix: give c:one and c:two outputs that do not hold each other, in [project.c.task] of urepo.toml",
                    one.trim_end_matches('/')
                )
            );
        }
        let mut found = projects(&[("one", &["./gen/."]), ("two", &["general"])]);
        assert_eq!(outputs(&mut found), Ok(()));
        assert_eq!(found[0].tasks[0].outputs, ["gen"]);
    }

    #[test]
    fn an_output_cannot_hold_or_lie_in_the_folder_of_another_project() {
        for (written, place) in [
            ("sub", "holds"),
            ("./sub/.", "holds"),
            ("SUB/dist", "is in"),
        ] {
            let mut found = projects(&[("gen", &[written])]);
            assert_eq!(
                outputs(&mut found).unwrap_err().to_string(),
                format!(
                    "c:gen writes {written}, which {place} c/sub, the folder of another project\n  fix: give c:gen an output that holds no other project and is in no other project, in urepo.toml"
                )
            );
        }
    }

    #[test]
    fn a_task_set_to_false_is_removed_and_must_exist() {
        let mut config = config();
        let project = ProjectConfig {
            removed: vec!["lint".to_owned()],
            ..ProjectConfig::default()
        };
        config.projects.insert("a".to_owned(), project);
        let kept = tasks(
            &config,
            "a",
            "python",
            vec![found("test", "t"), found("lint", "l")],
        )
        .unwrap();
        let names: Vec<&str> = kept.iter().map(|task| task.name.as_str()).collect();
        assert_eq!(names, ["test"]);
        assert_eq!(
            tasks(&config, "a", "python", vec![found("test", "t")])
                .unwrap_err()
                .to_string(),
            "project.a.task.lint = false removes lint, and a has no task lint\n  fix: remove lint = false from [project.a.task]"
        );
    }

    #[test]
    fn a_command_of_the_file_reads_the_tools_that_its_project_pins() {
        let mut config = config();
        config.tools = vec![urepo_api::Tool {
            name: "uv".to_owned(),
            version: "0.10.9".to_owned(),
        }];
        let mut project = ProjectConfig {
            tools: vec![urepo_api::Tool {
                name: "node".to_owned(),
                version: "24.0.0".to_owned(),
            }],
            ..ProjectConfig::default()
        };
        project.tasks.insert(
            "t".to_owned(),
            TaskConfig {
                run: Some(vec!["uv version".to_owned()]),
                ..TaskConfig::default()
            },
        );
        config.projects.insert("a".to_owned(), project);
        let found = tasks(&config, "a", "python", Vec::new()).unwrap();
        assert_eq!(found[0].tools, ["uv", "node"]);
    }

    #[test]
    fn a_task_that_the_file_changes_runs_alone() {
        let mut config = config();
        let mut project = ProjectConfig::default();
        project.tasks.insert(
            "test".to_owned(),
            TaskConfig {
                run: Some(vec!["echo custom".to_owned()]),
                ..TaskConfig::default()
            },
        );
        project.tasks.insert(
            "lint".to_owned(),
            TaskConfig {
                retries: Some(1),
                ..TaskConfig::default()
            },
        );
        config.projects.insert("b".to_owned(), project);
        let together = || {
            Some(urepo_api::Together {
                run: vec!["cargo test {each}".to_owned()],
                each: "-p b".to_owned(),
                failed: None,
            })
        };
        let mut test = found("test", "cargo test -p b");
        test.together = together();
        let mut lint = found("lint", "cargo clippy -p b");
        lint.together = together();
        let mut build = found("build", "cargo build -p b");
        build.together = together();
        let tasks = tasks(&config, "b", "rust", vec![test, lint, build]).unwrap();
        let by_name = |name: &str| tasks.iter().find(|task| task.name == name).unwrap();
        assert_eq!(by_name("test").together, None);
        assert_eq!(by_name("lint").together, None);
        assert_eq!(by_name("build").together, together());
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
            Err(ProjectError::File {
                line: None,
                message: "project.a.task.migrate has no command".to_owned(),
                fix: "add run = \"<command>\" to [project.a.task.migrate]".to_owned(),
            })
        );
    }
}
