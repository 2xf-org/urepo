//! Which tasks a run means, from the words that follow `urepo run`.

use urepo_api::{Config, Project, TaskName};

use urepo_api::path::inside;

use crate::task::run::error::TaskError;
use crate::words;

/// The tasks that `words` name, for projects below `folder`, a path from the
/// root of the repository. In a folder inside a project, with no project
/// below it, that is the project that holds it.
///
/// - Nothing names every check task below `folder`.
/// - `a:test` names one task.
/// - `a` or `a:` names every check task of the project `a`.
/// - `test` or `:test` names the task `test` of every project below `folder`.
///
/// # Errors
///
/// [`TaskError::Ambiguous`] when a word is both a project and a task,
/// [`TaskError::Unknown`] when it is neither, and [`TaskError::NoTask`] when
/// a project has no task of that name.
pub fn select(
    config: &Config,
    projects: &[Project],
    words: &[String],
    folder: &str,
) -> Result<Vec<TaskName>, TaskError> {
    let mut below: Vec<&Project> = projects
        .iter()
        .filter(|project| inside(&project.path, folder))
        .collect();
    if below.is_empty() {
        below.extend(
            projects
                .iter()
                .filter(|project| inside(folder, &project.path))
                .max_by_key(|project| project.path.len()),
        );
    }
    let mut selected = Vec::new();
    if words.is_empty() {
        for project in &below {
            selected.extend(check_tasks(config, project));
        }
    }
    for word in words {
        match word.split_once(':') {
            Some(("", task)) => selected.extend(task_everywhere(projects, &below, task, word)?),
            Some((project, "")) => {
                let Some(found) = projects.iter().find(|found| found.name == project) else {
                    let close = close_projects(projects, project);
                    return Err(TaskError::NoProject {
                        project: project.to_owned(),
                        fix: fix(close.iter().map(|name| format!("{name}:")), "urepo list"),
                    });
                };
                selected.extend(check_tasks(config, found));
            }
            Some((project, task)) => {
                let Some(found) = projects.iter().find(|found| found.name == project) else {
                    let close = close_projects(projects, project);
                    return Err(TaskError::NoProject {
                        project: project.to_owned(),
                        fix: fix(
                            close.iter().map(|name| format!("{name}:{task}")),
                            "urepo list",
                        ),
                    });
                };
                if found.task(task).is_none() {
                    let known: Vec<&str> =
                        found.tasks.iter().map(|task| task.name.as_str()).collect();
                    let close = words::nearest_close(task, &known);
                    return Err(TaskError::NoTask {
                        project: project.to_owned(),
                        task: task.to_owned(),
                        fix: fix(
                            close.iter().map(|name| format!("{project}:{name}")),
                            &format!("urepo list {project}"),
                        ),
                    });
                }
                selected.push(TaskName::new(project, task));
            }
            None => {
                let project = projects.iter().find(|project| &project.name == word);
                let is_task = below.iter().any(|project| project.task(word).is_some());
                match (project, is_task) {
                    (Some(_), true) => return Err(TaskError::Ambiguous { word: word.clone() }),
                    (Some(project), false) => selected.extend(check_tasks(config, project)),
                    (None, _) => {
                        selected.extend(task_everywhere(projects, &below, word, word)?);
                    }
                }
            }
        }
    }
    selected.sort();
    selected.dedup();
    Ok(selected)
}

/// The names of `projects` nearest to `name`, within two edits.
fn close_projects<'projects>(projects: &'projects [Project], name: &str) -> Vec<&'projects str> {
    let known: Vec<&str> = projects
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    words::nearest_close(name, &known)
}

/// `urepo run <target>` for each of `targets`, or `otherwise` when there is
/// none.
fn fix(targets: impl IntoIterator<Item = String>, otherwise: &str) -> String {
    let runs: Vec<String> = targets
        .into_iter()
        .map(|target| format!("urepo run {target}"))
        .collect();
    if runs.is_empty() {
        otherwise.to_owned()
    } else {
        runs.join(", or ")
    }
}

fn check_tasks(config: &Config, project: &Project) -> Vec<TaskName> {
    config
        .check
        .iter()
        .filter(|task| project.task(task).is_some())
        .map(|task| TaskName::new(&project.name, task))
        .collect()
}

fn task_everywhere(
    projects: &[Project],
    below: &[&Project],
    task: &str,
    word: &str,
) -> Result<Vec<TaskName>, TaskError> {
    let selected: Vec<TaskName> = below
        .iter()
        .filter(|project| project.task(task).is_some())
        .map(|project| TaskName::new(&project.name, task))
        .collect();
    if selected.is_empty() {
        let mut known: Vec<String> = below
            .iter()
            .flat_map(|project| project.tasks.iter())
            .map(|task| {
                if word.starts_with(':') {
                    format!(":{}", task.name)
                } else {
                    task.name.clone()
                }
            })
            .collect();
        if !word.starts_with(':') {
            known.extend(projects.iter().map(|project| project.name.clone()));
        }
        known.sort();
        known.dedup();
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        return Err(TaskError::Unknown {
            word: word.to_owned(),
            fix: fix(
                words::nearest_close(word, &known)
                    .into_iter()
                    .map(str::to_owned),
                "urepo list",
            ),
        });
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use urepo_api::Task;

    use super::*;

    fn project(name: &str, tasks: &[&str]) -> Project {
        Project {
            name: name.to_owned(),
            path: name.to_owned(),
            lang: "js".to_owned(),
            workspace: urepo_api::Workspace::default(),
            locked: None,
            needs: Vec::new(),
            deploy: None,
            tasks: tasks
                .iter()
                .map(|task| Task {
                    name: (*task).to_owned(),
                    run: vec![format!("npm run {task}")],
                    after: Vec::new(),
                    outputs: Vec::new(),
                    env: Vec::new(),
                    secrets: Vec::new(),
                    from: format!("{name}/package.json"),
                    tools: Vec::new(),
                    inputs: Vec::new(),
                    services: false,
                    shards: 1,
                    retries: 0,
                    runner: None,
                    together: None,
                })
                .collect(),
            services: None,
            tools: Vec::new(),
            failure: None,
        }
    }

    fn config() -> Config {
        Config {
            check: ["build", "test"].map(str::to_owned).to_vec(),
            ..Config::default()
        }
    }

    fn names(selected: Result<Vec<TaskName>, TaskError>) -> Vec<String> {
        selected.unwrap().iter().map(ToString::to_string).collect()
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn each_form_of_a_word_names_its_tasks() {
        let projects = [
            project("a", &["test", "dev"]),
            project("c", &["build", "test"]),
        ];
        let config = config();
        let select = |given: &[&str]| names(select(&config, &projects, &words(given), "."));
        assert_eq!(select(&[]), ["a:test", "c:build", "c:test"]);
        assert_eq!(select(&["test"]), ["a:test", "c:test"]);
        assert_eq!(select(&[":dev"]), ["a:dev"]);
        assert_eq!(select(&["c"]), ["c:build", "c:test"]);
        assert_eq!(select(&["c:"]), ["c:build", "c:test"]);
        assert_eq!(select(&["a:dev", "c:test"]), ["a:dev", "c:test"]);
    }

    #[test]
    fn a_word_that_is_a_project_and_a_task_is_refused() {
        let projects = [project("docs", &["build"]), project("c", &["docs"])];
        assert_eq!(
            select(&config(), &projects, &words(&["docs"]), "."),
            Err(TaskError::Ambiguous {
                word: "docs".to_owned()
            })
        );
    }

    #[test]
    fn a_folder_limits_the_projects() {
        let projects = [project("a", &["test"]), project("c", &["test"])];
        assert_eq!(names(select(&config(), &projects, &[], "c")), ["c:test"]);
    }

    #[test]
    fn a_folder_inside_a_project_means_that_project() {
        let mut root = project("acme", &["test"]);
        ".".clone_into(&mut root.path);
        let projects = [root, project("a", &["test"]), project("c", &["test"])];
        assert_eq!(
            names(select(&config(), &projects, &[], "a/src")),
            ["a:test"]
        );
        assert_eq!(
            names(select(
                &config(),
                &projects,
                &words(&["test"]),
                "a/src/deep"
            )),
            ["a:test"]
        );
        assert_eq!(
            names(select(&config(), &projects, &[], "docs")),
            ["acme:test"]
        );
    }

    #[test]
    fn an_unknown_word_and_a_missing_task_are_refused() {
        let projects = [project("a", &["test"])];
        assert!(matches!(
            select(&config(), &projects, &words(&["nothing"]), "."),
            Err(TaskError::Unknown { .. })
        ));
        assert!(matches!(
            select(&config(), &projects, &words(&["a:lint"]), "."),
            Err(TaskError::NoTask { .. })
        ));
        assert_eq!(
            select(&config(), &projects, &words(&["d:test"]), ".")
                .unwrap_err()
                .to_string(),
            "d is not a project\n  fix: urepo run a:test"
        );
    }

    #[test]
    fn the_fix_of_an_unknown_name_names_the_close_names() {
        let projects = [project("a", &["test", "lint"]), project("c", &["test"])];
        let error = |given: &str| {
            select(&config(), &projects, &words(&[given]), ".")
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            error("tset"),
            "tset is not a project or a task\n  fix: urepo run test"
        );
        assert_eq!(
            error("cc:test"),
            "cc is not a project\n  fix: urepo run c:test"
        );
        assert_eq!(
            error("a:tets"),
            "a has no task tets\n  fix: urepo run a:test"
        );
        assert_eq!(
            error(":lnit"),
            ":lnit is not a project or a task\n  fix: urepo run :lint"
        );
        assert_eq!(
            error("payments"),
            "payments is not a project or a task\n  fix: urepo list"
        );
        assert_eq!(
            error("c:deploy"),
            "c has no task deploy\n  fix: urepo list c"
        );
    }
}
