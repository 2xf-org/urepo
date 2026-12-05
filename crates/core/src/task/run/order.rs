//! The order of tasks: each task after the tasks that it waits for.

use std::collections::{BTreeMap, BTreeSet};

use urepo_api::{Project, TaskName};

pub(crate) use crate::links::ByName;
use crate::task::run::error::TaskError;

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
pub(crate) fn order(projects: &ByName<'_>, selected: &[TaskName]) -> Result<Order, TaskError> {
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
    let mut dependents: BTreeMap<&TaskName, Vec<&TaskName>> = BTreeMap::new();
    let mut waiting: BTreeMap<&TaskName, usize> = BTreeMap::new();
    for (task, found) in &waits {
        waiting.insert(task, found.len());
        for wait in found {
            dependents.entry(wait).or_default().push(task);
        }
    }
    let mut ready: BTreeSet<&TaskName> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(task, _)| *task)
        .collect();
    let mut ordered = Vec::with_capacity(waits.len());
    while let Some(task) = ready.pop_first() {
        ordered.push(task.clone());
        for dependent in dependents.get(task).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(dependent) {
                *count -= 1;
                if *count == 0 {
                    ready.insert(dependent);
                }
            }
        }
    }
    if ordered.len() < waits.len() {
        let done: BTreeSet<&TaskName> = ordered.iter().collect();
        let circle: Vec<String> = waits
            .keys()
            .filter(|task| !done.contains(task))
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

/// `roots`, and every task that one of them waits for, directly or through
/// another. An `after` that names no task adds nothing here: [`order`]
/// refuses it when such a task runs.
pub(crate) fn closure(projects: &ByName<'_>, roots: Vec<TaskName>) -> BTreeSet<TaskName> {
    let mut seen = BTreeSet::new();
    let mut queue = roots;
    while let Some(task) = queue.pop() {
        if seen.contains(&task) {
            continue;
        }
        if let Ok(found) = waits_of(projects, &task) {
            queue.extend(found);
        }
        seen.insert(task);
    }
    seen
}

/// The tasks that `task` waits for, from its `after`.
fn waits_of(projects: &ByName<'_>, task: &TaskName) -> Result<Vec<TaskName>, TaskError> {
    let project = find_project(projects, &task.project)?;
    let Some(found) = project.task(&task.task) else {
        return Err(TaskError::NoTask {
            project: task.project.clone(),
            task: task.task.clone(),
            fix: format!("urepo list {}", task.project),
        });
    };
    let mut waits = BTreeSet::new();
    for after in &found.after {
        if let Some(name) = after.strip_prefix('^') {
            for link in &project.needs {
                if projects
                    .get(link.project.as_str())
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
                    fix: format!("urepo list {}", wait.project),
                    project: wait.project,
                    task: wait.task,
                });
            }
            waits.insert(wait);
        }
    }
    Ok(waits.into_iter().collect())
}

fn find_project<'projects>(
    projects: &ByName<'projects>,
    name: &str,
) -> Result<&'projects Project, TaskError> {
    projects
        .get(name)
        .copied()
        .ok_or_else(|| TaskError::NoProject {
            project: name.to_owned(),
            fix: "urepo list".to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use urepo_api::{Link, Task};

    use super::*;
    use crate::links::by_name;

    fn project(name: &str, needs: &[&str], tasks: &[(&str, &[&str])]) -> Project {
        Project {
            name: name.to_owned(),
            path: name.to_owned(),
            lang: "python".to_owned(),
            workspace: urepo_api::Workspace::default(),
            locked: None,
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
        let projects = acme();
        let order = order(&by_name(&projects), &selected).unwrap();
        assert_eq!(
            names(&order.tasks),
            ["c:build", "c:test", "d:test", "a:test", "b:test"]
        );
        assert_eq!(names(&order.waits[&"a:test".parse().unwrap()]), ["d:test"]);
    }

    #[test]
    fn the_tasks_that_a_task_waits_for_join_the_run() {
        let projects = acme();
        let order = order(&by_name(&projects), &["a:test".parse().unwrap()]).unwrap();
        assert_eq!(names(&order.tasks), ["d:test", "a:test"]);
    }

    #[test]
    fn tasks_that_wait_for_each_other_are_refused() {
        let projects = vec![project("a", &[], &[("x", &["y"]), ("y", &["x"])])];
        assert_eq!(
            order(&by_name(&projects), &["a:x".parse().unwrap()]),
            Err(TaskError::Circle {
                tasks: "a:x, a:y".to_owned()
            })
        );
    }

    #[test]
    fn the_closure_holds_each_task_that_a_root_waits_for() {
        let projects = acme();
        let closure = closure(&by_name(&projects), vec!["c:test".parse().unwrap()]);
        let names: Vec<String> = closure.iter().map(ToString::to_string).collect();
        assert_eq!(names, ["c:build", "c:test"]);
    }

    #[test]
    fn an_after_that_names_no_task_is_refused() {
        let projects = vec![
            project("a", &[], &[("x", &["d:build"])]),
            project("d", &[], &[]),
        ];
        assert!(matches!(
            order(&by_name(&projects), &["a:x".parse().unwrap()]),
            Err(TaskError::NoTask { .. })
        ));
    }
}
