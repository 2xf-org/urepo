//! The check that the configuration resolves into a graph.

use crate::check::check::{Check, CheckName, Findings};
use crate::config::{ConfigError, FileCheck, ProblemView};
use crate::error::Error;
use crate::graph::Graph;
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
/// files, and the check says they are why the graph is missing.
pub(crate) async fn resolve<'session>(session: &'session Session<'_>) -> Resolved<'session> {
    let mut findings = Findings::default();
    let mut files = Vec::new();
    let graph = match session.registry() {
        Ok(_) => match session.graph().await {
            Ok(graph) => Some(graph),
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
