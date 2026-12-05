//! The units of a run: each one starts one process. A unit is one row, or
//! the rows of the projects of one workspace whose task one command runs
//! together.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use urepo_api::{Shard, TaskName};

use crate::links::ByName;
use crate::task::run::order::Order;
use crate::task::run::outcome::Row;

/// The rows that start together, with the units that they wait for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unit {
    /// The rows, by name.
    pub(crate) rows: Vec<Row>,
    /// The units that come first, by their place in the list.
    pub(crate) waits: BTreeSet<usize>,
}

/// The rows of `task`: one for each shard of a task with `shards`, or one
/// for the whole task. With `only`, the shard of a CI job, a task with as
/// many shards has only that one.
pub(crate) fn rows(projects: &ByName<'_>, task: &TaskName, only: Option<Shard>) -> Vec<Row> {
    let count = projects
        .get(task.project.as_str())
        .and_then(|project| project.task(&task.task))
        .map_or(1, |found| found.shards);
    if count <= 1 {
        return vec![Row {
            task: task.clone(),
            shard: None,
        }];
    }
    (1..=count)
        .map(|index| Shard { index, count })
        .filter(|shard| only.is_none_or(|only| only.count != count || only == *shard))
        .map(|shard| Row {
            task: task.clone(),
            shard: Some(shard),
        })
        .collect()
}

/// The units of `order`, in its order. With `only`, the shard of a CI job,
/// each task of `named` has only that shard, and each task that it waits
/// for has every shard. The tasks of one name that projects of one
/// workspace run with one command, as `together` says, are one unit, unless
/// they are in `alone`, such as a task that gets the words after `--`.
/// When such a unit would wait for itself, every row is its own unit.
pub(crate) fn units(
    projects: &ByName<'_>,
    order: &Order,
    only: Option<Shard>,
    named: &BTreeSet<TaskName>,
    alone: &BTreeSet<TaskName>,
) -> Vec<Unit> {
    let asked = Asked { only, named, alone };
    let grouped = build(projects, order, &asked, Grouping::Together);
    if acyclic(&grouped) {
        grouped
    } else {
        build(projects, order, &asked, Grouping::Alone)
    }
}

/// Whether the rows that one command can run share a unit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grouping {
    Together,
    Alone,
}

/// What a run asks of its units.
struct Asked<'asked> {
    only: Option<Shard>,
    named: &'asked BTreeSet<TaskName>,
    alone: &'asked BTreeSet<TaskName>,
}

fn build(projects: &ByName<'_>, order: &Order, asked: &Asked<'_>, grouping: Grouping) -> Vec<Unit> {
    let mut units: Vec<Vec<Row>> = Vec::new();
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    let mut of_task: BTreeMap<&TaskName, Vec<usize>> = BTreeMap::new();
    for task in &order.tasks {
        let group = (grouping == Grouping::Together)
            .then(|| group_of(projects, task, asked.alone))
            .flatten();
        let only = asked.only.filter(|_| asked.named.contains(task));
        for row in rows(projects, task, only) {
            let index = match group.as_ref().and_then(|group| groups.get(group)) {
                Some(index) => *index,
                None => {
                    units.push(Vec::new());
                    let index = units.len() - 1;
                    if let Some(group) = &group {
                        groups.insert(group.clone(), index);
                    }
                    index
                }
            };
            units[index].push(row);
            of_task.entry(task).or_default().push(index);
        }
    }
    units
        .into_iter()
        .enumerate()
        .map(|(index, rows)| {
            let waits = rows
                .iter()
                .flat_map(|row| order.waits.get(&row.task).into_iter().flatten())
                .flat_map(|wait| of_task.get(wait).into_iter().flatten().copied())
                .filter(|wait| *wait != index)
                .collect();
            Unit { rows, waits }
        })
        .collect()
}

/// What the tasks that run with `task` in one command share, or `None` when
/// it runs alone.
fn group_of(projects: &ByName<'_>, task: &TaskName, alone: &BTreeSet<TaskName>) -> Option<String> {
    if alone.contains(task) {
        return None;
    }
    let project = projects.get(task.project.as_str())?;
    let found = project.task(&task.task)?;
    let together = found.together.as_ref()?;
    if found.shards > 1 || found.services {
        return None;
    }
    let mut same = found.clone();
    same.together = None;
    same.from.clear();
    same.after.clear();
    same.run.clear();
    Some(serde_json::json!([project.lang, project.workspace.path, together.run, same]).to_string())
}

/// Whether no unit of `units` waits for itself, through others.
fn acyclic(units: &[Unit]) -> bool {
    let mut waiting: Vec<usize> = units.iter().map(|unit| unit.waits.len()).collect();
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); units.len()];
    for (index, unit) in units.iter().enumerate() {
        for wait in &unit.waits {
            dependents[*wait].push(index);
        }
    }
    let mut ready: VecDeque<usize> = (0..units.len())
        .filter(|index| waiting[*index] == 0)
        .collect();
    let mut done = 0;
    while let Some(index) = ready.pop_front() {
        done += 1;
        for dependent in &dependents[index] {
            waiting[*dependent] -= 1;
            if waiting[*dependent] == 0 {
                ready.push_back(*dependent);
            }
        }
    }
    done == units.len()
}
