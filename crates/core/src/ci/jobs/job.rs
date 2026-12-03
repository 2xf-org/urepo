//! A job of the check workflow: one top-level project on one runner label.
//!
//! A top-level project is a project whose folder lies inside no other
//! project's folder, except the root project's: the root project, when the
//! workspace root is one, is a top-level project of its own tasks only, so
//! that the projects below it still get jobs of their own. A nested project's
//! tasks join the job of the top-level project that encloses it.
//!
//! A task with `exclusive = true` runs alone on a machine of its own: it gets
//! a job of its own, identified by the task and its runner label.
//!
//! A task without a `runner` key defaults to `ubuntu-latest`. A task with
//! `confirm` is never part of a job, because no person answers in continuous
//! integration.
//!
//! On the main branch a contract's `check` task also gets one job per live
//! commit of a bound peer whose contract hash differs, identified by
//! the task, its runner label and the peer commit.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::{Component, Path};

use crate::ci::ci_error::CiError;
use crate::graph::Graph;
use crate::model::{Project, ProjectName, Task, TaskAddress, TaskName, runner_label};
use crate::release::PeerCheck;

/// The identifier of a job: `<project>+<runner>`, such as
/// `hub+linux-8cpu`; for an exclusive task, `<project>:<task>+<runner>`, such
/// as `hub:e2e+linux-8cpu`; or for a contract's check against a peer,
/// `<project>:<task>+<runner>+<commit>`, such as
/// `hub:compat+ubuntu-latest+7c1e0d4a`. No part may hold `+`, and every
/// character is one a shell and a URL take as it is, so it survives a GitHub
/// matrix.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct JobId {
    /// The top-level project, or the project of the job's one task.
    pub project: ProjectName,
    /// The runner label.
    pub runner: String,
    /// What the job runs.
    pub kind: JobKind,
}

/// What a job runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum JobKind {
    /// The tasks of a top-level project and the projects nested in it.
    Project,
    /// One task with `exclusive = true` of the job's project.
    Exclusive(TaskName),
    /// A contract's check against a peer commit.
    Check(PeerCheck),
}

impl JobId {
    /// Reads `<project>+<runner>`, `<project>:<task>+<runner>` or
    /// `<project>:<task>+<runner>+<commit>`.
    ///
    /// # Errors
    ///
    /// [`CiError::JobId`] when `text` is of none of these forms.
    pub(crate) fn parse(text: &str) -> Result<Self, CiError> {
        let refuse = || CiError::JobId {
            id: text.to_owned(),
        };
        let parts: Vec<&str> = text.split('+').collect();
        match parts.as_slice() {
            [owner, runner] if runner_label::is_plain(runner) => {
                let runner = (*runner).to_owned();
                if owner.contains(':') {
                    let task: TaskAddress = owner.parse().map_err(|_| refuse())?;
                    return Ok(Self {
                        project: task.project,
                        runner,
                        kind: JobKind::Exclusive(task.task),
                    });
                }
                Ok(Self {
                    project: owner.parse().map_err(|_| refuse())?,
                    runner,
                    kind: JobKind::Project,
                })
            }
            [task, runner, peer] if runner_label::is_plain(runner) => {
                let task: TaskAddress = task.parse().map_err(|_| refuse())?;
                Ok(Self {
                    project: task.project.clone(),
                    runner: (*runner).to_owned(),
                    kind: JobKind::Check(PeerCheck {
                        task,
                        peer: peer.parse().map_err(|_| refuse())?,
                    }),
                })
            }
            _ => Err(refuse()),
        }
    }
}

impl Display for JobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            JobKind::Project => write!(formatter, "{}+{}", self.project, self.runner),
            JobKind::Exclusive(task) => {
                write!(formatter, "{}:{task}+{}", self.project, self.runner)
            }
            JobKind::Check(check) => {
                write!(formatter, "{}+{}+{}", check.task, self.runner, check.peer)
            }
        }
    }
}

/// The runner label of `task`.
pub(crate) fn runner_of(task: &Task) -> &str {
    task.runner.as_deref().unwrap_or(runner_label::DEFAULT)
}

/// Every task that continuous integration runs directly, by the job it
/// belongs to: every task of the workspace except those with `confirm` and
/// local-only tasks with no outputs (such as dependency installs), which
/// still run as predecessors whenever a job's task waits for them.
///
/// # Errors
///
/// [`CiError::Runner`] for a runner label a job identifier cannot carry.
pub(crate) fn jobs_of(graph: &Graph) -> Result<BTreeMap<TaskAddress, JobId>, CiError> {
    let mut jobs = BTreeMap::new();
    for project in graph.projects() {
        let top = top_level(graph, project);
        for task in project
            .tasks
            .values()
            .filter(|task| task.confirm.is_none() && !(task.local && task.outputs.is_empty()))
        {
            let address = TaskAddress {
                project: project.name.clone(),
                task: task.name.clone(),
            };
            let runner = runner_of(task);
            if !runner_label::is_plain(runner) {
                return Err(CiError::Runner {
                    task: address,
                    runner: runner.to_owned(),
                });
            }
            let id = if task.exclusive {
                JobId {
                    project: project.name.clone(),
                    runner: runner.to_owned(),
                    kind: JobKind::Exclusive(task.name.clone()),
                }
            } else {
                JobId {
                    project: top.clone(),
                    runner: runner.to_owned(),
                    kind: JobKind::Project,
                }
            };
            jobs.insert(address, id);
        }
    }
    Ok(jobs)
}

/// Whether `name` is a top-level project of `graph`.
pub(crate) fn is_top_level(graph: &Graph, name: &ProjectName) -> bool {
    graph
        .project(name)
        .is_some_and(|project| top_level(graph, project) == *name)
}

/// The top-level project whose job runs the tasks of `project`: the
/// outermost project other than the root project whose folder holds it, or
/// the root project for its own tasks.
fn top_level(graph: &Graph, project: &Project) -> ProjectName {
    if is_root(&project.folder) {
        return project.name.clone();
    }
    graph
        .projects()
        .filter(|other| !is_root(&other.folder) && project.folder.starts_with(&other.folder))
        .min_by_key(|other| other.folder.components().count())
        .map_or_else(|| project.name.clone(), |outermost| outermost.name.clone())
}

/// Whether `folder`, relative to the workspace root, is the root itself.
fn is_root(folder: &Path) -> bool {
    folder
        .components()
        .all(|component| component == Component::CurDir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_identifier_reads_back_what_it_prints() {
        let id = JobId::parse("hub/api+linux-8cpu").expect("the identifier is valid");
        assert_eq!(id.project.as_str(), "hub/api");
        assert_eq!(id.runner, "linux-8cpu");
        assert_eq!(id.to_string(), "hub/api+linux-8cpu");
        let check = JobId::parse("hub:compat+ubuntu-latest+7c1e0d4a").expect("valid");
        assert_eq!(check.project.as_str(), "hub");
        assert!(matches!(check.kind, JobKind::Check(_)));
        assert_eq!(check.to_string(), "hub:compat+ubuntu-latest+7c1e0d4a");
        let alone = JobId::parse("hub/api:e2e+linux-8cpu").expect("valid");
        assert_eq!(alone.project.as_str(), "hub/api");
        assert_eq!(alone.kind, JobKind::Exclusive("e2e".parse().unwrap()));
        assert_eq!(alone.to_string(), "hub/api:e2e+linux-8cpu");
    }

    #[test]
    fn an_identifier_without_both_parts_is_refused() {
        for text in [
            "hub",
            "+linux",
            "hub+",
            "hub+a+b",
            "hub+a b",
            "hu b+linux",
            "hub:t+a+zz",
            "hub:t+a+abcd+x",
            "hub:+linux",
            ":e2e+linux",
        ] {
            assert!(JobId::parse(text).is_err(), "{text}");
        }
    }
}
