//! The order of tasks: each task after the tasks that it waits for.

use std::collections::{BTreeMap, BTreeSet};

use urepo_api::{Project, TaskName};

use crate::task::error::TaskError;

/// The tasks of a run, with the tasks that each one waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    /// Every task of the run, each after the tasks that it waits for, by
    /// name among the tasks that are ready at the same time.
    pub(crate) tasks: Vec<TaskName>,
    /// The tasks that each task waits for.
    pub(crate) waits: BTreeMap<TaskName, Vec<TaskName>>,
}

/// The order of `selected` and of every task that they wait for.
///
/// # Errors
///
/// [`TaskError::NoTask`] when `after` names a task that does not exist, and
/// [`TaskError::Circle`] when tasks wait for each other.
pub(crate) fn order(projects: &[Project], selected: &[TaskName]) -> Result<Order, TaskError> {
    let mut waits: BTreeMap<TaskName, Vec<TaskName>> = BTreeMap::new();
    let mut queue: Vec<TaskName> = selected.to_vec();
    while let Some(task) = queue.pop() {
        if waits.contains_key(&task) {
            continue;
        }
        let found = waits_of(projects, &task)?;
        queue.extend(found.iter().cloned());
        waits.insert(task, found);
    }
    let mut waiting: BTreeMap<&TaskName, usize> = waits
        .iter()
        .map(|(task, found)| (task, found.len()))
        .collect();
    let mut ready: BTreeSet<&TaskName> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(task, _)| *task)
        .collect();
    let mut ordered = Vec::with_capacity(waits.len());
    while let Some(task) = ready.pop_first() {
        ordered.push(task.clone());
        for (other, found) in &waits {
            if found.contains(task)
                && let Some(count) = waiting.get_mut(other)
            {
                *count -= found.iter().filter(|wait| *wait == task).count();
                if *count == 0 {
                    ready.insert(other);
                }
            }
        }
    }
    if ordered.len() < waits.len() {
        let circle: Vec<String> = waits
            .keys()
            .filter(|task| !ordered.contains(task))
            .map(ToString::to_string)
            .collect();
        return Err(TaskError::Circle {
            tasks: circle.join(", "),
        });
    }
    Ok(Order {
        tasks: ordered,
        waits,
    })
}

/// The tasks that `task` waits for, from its `after`.
fn waits_of(projects: &[Project], task: &TaskName) -> Result<Vec<TaskName>, TaskError> {
    let project = find_project(projects, &task.project)?;
    let Some(found) = project.task(&task.task) else {
        return Err(TaskError::NoTask {
            project: task.project.clone(),
            task: task.task.clone(),
        });
    };
    let mut waits = BTreeSet::new();
    for after in &found.after {
        if let Some(name) = after.strip_prefix('^') {
            for link in &project.needs {
                if project_of(projects, &link.project)
                    .is_some_and(|needed| needed.task(name).is_some())
                {
                    waits.insert(TaskName::new(&link.project, name));
                }
            }
        } else {
            let wait = match after.split_once(':') {
                Some((other, name)) => TaskName::new(other, name),
                None => TaskName::new(&project.name, after),
            };
            if find_project(projects, &wait.project)?
                .task(&wait.task)
                .is_none()
            {
                return Err(TaskError::NoTask {
                    project: wait.project,
                    task: wait.task,
                });
            }
            waits.insert(wait);
        }
    }
    Ok(waits.into_iter().collect())
}

fn project_of<'projects>(projects: &'projects [Project], name: &str) -> Option<&'projects Project> {
    projects.iter().find(|project| project.name == name)
}

fn find_project<'projects>(
    projects: &'projects [Project],
    name: &str,
) -> Result<&'projects Project, TaskError> {
    project_of(projects, name).ok_or_else(|| TaskError::Unknown {
        word: name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use urepo_api::{Link, Task};

    use super::*;

    fn project(name: &str, needs: &[&str], tasks: &[(&str, &[&str])]) -> Project {
        Project {
            name: name.to_owned(),
            path: name.to_owned(),
            lang: "python".to_owned(),
            needs: needs
                .iter()
                .map(|needed| Link {
                    project: (*needed).to_owned(),
                    from: format!("{name}/pyproject.toml"),
                })
                .collect(),
            deploy: None,
            tasks: tasks
                .iter()
                .map(|(task, after)| Task {
                    name: (*task).to_owned(),
                    run: vec![(*task).to_owned()],
                    after: after.iter().map(|after| (*after).to_owned()).collect(),
                    outputs: Vec::new(),
                    env: Vec::new(),
                    secrets: Vec::new(),
                    from: "python".to_owned(),
                    unsupported: Vec::new(),
                })
                .collect(),
            unsupported: Vec::new(),
        }
    }

    fn acme() -> Vec<Project> {
        vec![
            project("a", &["d"], &[("test", &["^test"])]),
            project("b", &["d"], &[("test", &["^test"])]),
            project("c", &[], &[("build", &["^build"]), ("test", &["build"])]),
            project("d", &[], &[("test", &["^test"])]),
        ]
    }

    fn names(tasks: &[TaskName]) -> Vec<String> {
        tasks.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_task_comes_after_the_tasks_that_it_waits_for() {
        let selected = ["a:test", "b:test", "c:test", "d:test"].map(|name| name.parse().unwrap());
        let order = order(&acme(), &selected).unwrap();
        assert_eq!(
            names(&order.tasks),
            ["c:build", "c:test", "d:test", "a:test", "b:test"]
        );
        assert_eq!(names(&order.waits[&"a:test".parse().unwrap()]), ["d:test"]);
    }

    #[test]
    fn the_tasks_that_a_task_waits_for_join_the_run() {
        let order = order(&acme(), &["a:test".parse().unwrap()]).unwrap();
        assert_eq!(names(&order.tasks), ["d:test", "a:test"]);
    }

    #[test]
    fn tasks_that_wait_for_each_other_are_refused() {
        let projects = vec![project("a", &[], &[("x", &["y"]), ("y", &["x"])])];
        assert_eq!(
            order(&projects, &["a:x".parse().unwrap()]),
            Err(TaskError::Circle {
                tasks: "a:x, a:y".to_owned()
            })
        );
    }

    #[test]
    fn an_after_that_names_no_task_is_refused() {
        let projects = vec![
            project("a", &[], &[("x", &["d:build"])]),
            project("d", &[], &[]),
        ];
        assert!(matches!(
            order(&projects, &["a:x".parse().unwrap()]),
            Err(TaskError::NoTask { .. })
        ));
    }
}
