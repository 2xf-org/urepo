//! The check that the configuration resolves into a graph.

use crate::check::check::{Check, CheckName, Findings};
use crate::config::{ConfigError, FileCheck, ProblemView};
use crate::error::Error;
use crate::graph::Graph;
use crate::model::{TaskAddress, words};
use crate::session::Session;

/// What resolving the graph came to.
pub(crate) struct Resolved<'session> {
    /// The graph, when it resolved.
    pub(crate) graph: Option<&'session Graph>,
    /// The check of the graph.
    pub(crate) check: Check,
    /// The project files that have problems, which only the graph reads.
    pub(crate) files: Vec<FileCheck>,
}

/// Resolves the graph of the session's workspace. What stops it becomes the
/// problem of the check; the problems of project files are returned as
/// files, and the check says they are why the graph is missing. A graph
/// that resolves is checked for tasks that name a runner continuous
/// integration never uses.
pub(crate) async fn resolve<'session>(session: &'session Session<'_>) -> Resolved<'session> {
    let mut findings = Findings::default();
    let mut files = Vec::new();
    let graph = match session.registry() {
        Ok(_) => match session.graph().await {
            Ok(graph) => {
                check_runners(graph, &mut findings);
                Some(graph)
            }
            Err(Error::Config(ConfigError::Problems { files: found })) => {
                findings.problem(
                    "the graph cannot be resolved while project files have problems, listed under the files",
                );
                files = found
                    .into_iter()
                    .map(|file| FileCheck {
                        path: file.path,
                        problems: file.problems.into_iter().map(ProblemView::from).collect(),
                    })
                    .collect();
                None
            }
            Err(error) => {
                findings.problem(error.to_string());
                None
            }
        },
        Err(error) => {
            findings.problem(error.to_string());
            None
        }
    };
    Resolved {
        graph,
        check: findings.into_check(CheckName::Graph),
        files,
    }
}

/// One problem that names every task with its own runner that continuous
/// integration never runs because the task is local and has no outputs. A
/// task with `confirm` is left out: it needs a person, not a setting.
fn check_runners(graph: &Graph, findings: &mut Findings) {
    let default = graph.workspace().runner.as_ref();
    let unused: Vec<String> = graph
        .projects()
        .flat_map(|project| {
            project
                .tasks
                .values()
                .filter(|task| {
                    task.runner.is_some()
                        && task.runner.as_ref() != default
                        && task.confirm.is_none()
                        && !task.in_ci()
                })
                .map(|task| {
                    let address = TaskAddress {
                        project: project.name.clone(),
                        task: task.name.clone(),
                    };
                    format!("`{address}`")
                })
        })
        .collect();
    if !unused.is_empty() {
        findings.problem(format!(
            "continuous integration never runs {}: each names a runner, but is local and has \
             no outputs; set `local = false` on each, and `cache = true` with `outputs` where \
             its outputs are known",
            words::names(unused)
        ));
    }
}
