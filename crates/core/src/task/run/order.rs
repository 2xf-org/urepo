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
        let circle: BTreeSet<&TaskName> =
            waits.keys().filter(|task| !done.contains(task)).collect();
        let tasks: Vec<String> = circle.iter().map(ToString::to_string).collect();
        let tasks = tasks.join(", ");
        let links = links_of(projects, &waits, &circle);
        return Err(match links.first() {
            Some((project, needed)) => TaskError::LinkCircle {
                tasks,
                links: links
                    .iter()
                    .map(|(project, needed)| format!("{project} needs {needed}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                project: project.clone(),
                needed: needed.clone(),
            },
            None => TaskError::Circle { tasks },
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
///
/// `^name` waits for `name` in each project that the project needs. A
/// project that has no task `name` passes the wait on to the projects that
/// it needs in turn.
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
            let mut seen: BTreeSet<&str> = BTreeSet::from([project.name.as_str()]);
            let mut queue: Vec<&str> = project
                .needs
                .iter()
                .map(|link| link.project.as_str())
                .collect();
            while let Some(needed) = queue.pop() {
                if !seen.insert(needed) {
                    continue;
                }
                let Some(needed) = projects.get(needed) else {
                    continue;
                };
                if needed.task(name).is_some() {
                    waits.insert(TaskName::new(&needed.name, name));
                } else {
                    queue.extend(needed.needs.iter().map(|link| link.project.as_str()));
                }
            }
        } else {
            let wait = match after.split_once(':') {
                Some((other, name)) => TaskName::new(other, name),
                None => TaskName::new(&project.name, after),
            };
            let named = projects.get(wait.project.as_str());
            if named.is_none_or(|named| named.task(&wait.task).is_none()) {
                let rest: Vec<String> = found
                    .after
                    .iter()
                    .filter(|other| *other != after)
                    .map(|other| format!("{other:?}"))
                    .collect();
                return Err(TaskError::After {
                    task: task.to_string(),
                    after: after.clone(),
                    missing: if named.is_none() {
                        format!("{} is not a project", wait.project)
                    } else {
                        format!("{} has no task {}", wait.project, wait.task)
                    },
                    table: format!("project.{}.task.{}", project.name, found.name),
                    rest: rest.join(", "),
                });
            }
            waits.insert(wait);
        }
    }
    Ok(waits.into_iter().collect())
}

/// Why the tasks of `circle` wait for each other: for each wait that comes
/// from `^`, the link of the projects, such as `a needs d`.
fn links_of(
    projects: &ByName<'_>,
    waits: &BTreeMap<TaskName, Vec<TaskName>>,
    circle: &BTreeSet<&TaskName>,
) -> Vec<(String, String)> {
    let mut links = Vec::new();
    for task in circle {
        let Some(project) = projects.get(task.project.as_str()) else {
            continue;
        };
        for wait in waits.get(*task).into_iter().flatten() {
            if circle.contains(wait)
                && wait.project != task.project
                && project
                    .needs
                    .iter()
                    .any(|link| link.project == wait.project)
            {
                links.push((task.project.clone(), wait.project.clone()));
            }
        }
    }
    links.sort();
    links.dedup();
    links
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
                    only_tests: false,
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
            failure: None,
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
    fn an_after_that_names_no_task_names_the_line_of_the_file() {
        let projects = vec![
            project("a", &[], &[("x", &["d:build", "y"]), ("y", &[])]),
            project("d", &[], &[]),
        ];
        assert_eq!(
            order(&by_name(&projects), &["a:x".parse().unwrap()])
                .unwrap_err()
                .to_string(),
            "a:x waits for d:build, and d has no task build\n  fix: write after = [\"y\"] in [project.a.task.x] of urepo.toml"
        );
        let projects = vec![project("a", &[], &[("x", &["q:build"])])];
        assert_eq!(
            order(&by_name(&projects), &["a:x".parse().unwrap()])
                .unwrap_err()
                .to_string(),
            "a:x waits for q:build, and q is not a project\n  fix: write after = [] in [project.a.task.x] of urepo.toml"
        );
    }

    #[test]
    fn a_caret_passes_through_a_project_that_lacks_the_task() {
        let projects = vec![
            project("a", &["m"], &[("build", &["^build"])]),
            project("m", &["c"], &[]),
            project("c", &[], &[("build", &["^build"])]),
        ];
        let order = order(&by_name(&projects), &["a:build".parse().unwrap()]).unwrap();
        assert_eq!(names(&order.tasks), ["c:build", "a:build"]);
    }

    #[test]
    fn a_circle_of_links_names_the_links_and_without() {
        let projects = vec![
            project("a", &["d"], &[("test", &["^test"])]),
            project("d", &["e"], &[("test", &["^test"])]),
            project("e", &["a"], &[("test", &["^test"])]),
        ];
        assert_eq!(
            order(&by_name(&projects), &["a:test".parse().unwrap()])
                .unwrap_err()
                .to_string(),
            "a:test, d:test, e:test wait for each other, because a needs d, d needs e, e needs a\n  fix: write without = [\"d\"] in [project.a] of urepo.toml, or remove the link from the manifest of a"
        );
    }
}
