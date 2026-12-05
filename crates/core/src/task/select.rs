//! Which tasks a run means, from the words that follow `urepo run`.

use urepo_api::{Config, Project, TaskName};

use crate::task::error::TaskError;
use urepo_api::path::inside;

/// The tasks that `words` name, for projects below `folder`, a path from the
/// root of the repository.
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
    let below: Vec<&Project> = projects
        .iter()
        .filter(|project| inside(&project.path, folder))
        .collect();
    let mut selected = Vec::new();
    if words.is_empty() {
        for project in &below {
            selected.extend(check_tasks(config, project));
        }
    }
    for word in words {
        match word.split_once(':') {
            Some(("", task)) => selected.extend(task_everywhere(&below, task, word)?),
            Some((project, "")) => selected.extend(check_tasks(config, find(projects, project)?)),
            Some((project, task)) => {
                let found = find(projects, project)?;
                if found.task(task).is_none() {
                    return Err(TaskError::NoTask {
                        project: project.to_owned(),
                        task: task.to_owned(),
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
                    (None, _) => selected.extend(task_everywhere(&below, word, word)?),
                }
            }
        }
    }
    selected.sort();
    selected.dedup();
    Ok(selected)
}

fn find<'projects>(
    projects: &'projects [Project],
    name: &str,
) -> Result<&'projects Project, TaskError> {
    projects
        .iter()
        .find(|project| project.name == name)
        .ok_or_else(|| TaskError::NoProject {
            project: name.to_owned(),
        })
}

fn check_tasks(config: &Config, project: &Project) -> Vec<TaskName> {
    config
        .check
        .iter()
        .filter(|task| project.task(task).is_some())
        .map(|task| TaskName::new(&project.name, task))
        .collect()
}

fn task_everywhere(below: &[&Project], task: &str, word: &str) -> Result<Vec<TaskName>, TaskError> {
    let selected: Vec<TaskName> = below
        .iter()
        .filter(|project| project.task(task).is_some())
        .map(|project| TaskName::new(&project.name, task))
        .collect();
    if selected.is_empty() {
        return Err(TaskError::Unknown {
            word: word.to_owned(),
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
                    unsupported: Vec::new(),
                })
                .collect(),
            unsupported: Vec::new(),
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
            "d is not a project\n  fix: urepo list"
        );
    }
}
