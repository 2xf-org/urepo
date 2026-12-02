//! The check that the configuration resolves into a graph.

use crate::check::check::{Check, CheckName, Findings};
use crate::config::{ConfigError, FileCheck, ProblemView};
use crate::error::Error;
use crate::graph::{Graph, GraphError};
use crate::model::Contract;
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
            Ok(graph) => {
                contract_checks(graph, &mut findings);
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

/// The rule of `urepo ci jobs` for each contract's `check` task: it names
/// `UREPO_PEER_COMMIT` in `pass`, or it is a problem. A check that does is
/// noted, since it also runs in ordinary jobs with the variable empty.
fn contract_checks(graph: &Graph, findings: &mut Findings) {
    let refused = graph.checks_without_peer();
    for error in &refused {
        findings.problem(error.to_string());
    }
    for contract in graph.workspace().contracts.values() {
        let Some(check) = &contract.check else {
            continue;
        };
        let without_peer = refused.iter().any(
            |error| matches!(error, GraphError::CheckWithoutPeer { task, .. } if task == check),
        );
        if without_peer {
            continue;
        }
        findings.note(format!(
            "the check {check} of contract `{}` also runs in ordinary jobs with {} \
             empty, and must succeed there",
            contract.name,
            Contract::PEER_COMMIT
        ));
    }
}
