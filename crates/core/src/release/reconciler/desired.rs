//! The desired commit of a release.

use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::reconciler::gates;
use crate::release::release_error::ReleaseError;
use crate::release::request::{Request, Waiver};
use crate::release::subject::{self, Subject};

/// What a release should make live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Desired {
    /// The newest request sets the commit, resolved to a full commit of the
    /// main branch.
    Requested {
        /// The request.
        request: Box<Request>,
        /// Its commit, in full.
        commit: Commit,
    },
    /// An automatic environment takes the newest commit of the main branch
    /// that changes the project or a project it depends on and passes its
    /// checks.
    Auto {
        /// That commit.
        commit: Commit,
    },
    /// Nothing is desired.
    Nothing {
        /// Why, for the report.
        reason: String,
    },
}

impl Desired {
    /// The desired commit, if any.
    pub(crate) fn commit(&self) -> Option<&Commit> {
        match self {
            Self::Requested { commit, .. } | Self::Auto { commit } => Some(commit),
            Self::Nothing { .. } => None,
        }
    }

    /// The request that set the commit, if one did.
    pub(crate) fn request(&self) -> Option<&Request> {
        match self {
            Self::Requested { request, .. } => Some(request),
            Self::Auto { .. } | Self::Nothing { .. } => None,
        }
    }

    /// The waiver of `gate`, when the request waives it.
    pub(crate) fn waiver(&self, gate: Gate) -> Option<&Waiver> {
        self.request()?
            .inputs
            .waiver
            .as_ref()
            .filter(|waiver| waiver.gate == gate)
    }

    /// The desired commit of `subject`: the newest request, or in an
    /// automatic environment the newest passing commit up to `main`, the head
    /// of the main branch, looking no further back than `live`.
    pub(crate) async fn read(
        sys: &dyn Sys,
        graph: &Graph,
        reach: Reach<'_>,
        subject: &Subject<'_>,
        main: &Commit,
        live: Option<&Commit>,
    ) -> Result<Self, ReleaseError> {
        if subject.environment.auto {
            return automatic(sys, graph, reach, subject, main, live).await;
        }
        let branch = subject::main_branch(graph)?;
        let address = subject.address();
        let Some(request) = reach.github.newest_request(sys, &address, branch).await? else {
            return Ok(Self::Nothing {
                reason: format!("no request for {address}"),
            });
        };
        let named = &request.inputs.commit;
        Ok(match reach.history.on_branch(sys, named, branch).await? {
            Some(commit) => Self::Requested {
                request: Box::new(request),
                commit,
            },
            None => Self::Nothing {
                reason: format!(
                    "the newest request, run {}, names {named}, which is not a commit of \
                         `{branch}`",
                    request.run
                ),
            },
        })
    }
}

/// The newest commit up to `main` that changes the project or a dependency
/// and passes its checks. The search stops at `live`, so a failing commit
/// never rolls an environment back.
pub(crate) async fn automatic(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    main: &Commit,
    live: Option<&Commit>,
) -> Result<Desired, ReleaseError> {
    let folders = subject.folders(graph);
    let commits = reach.history.commits(sys, None, main, &folders).await?;
    for commit in commits {
        if live == Some(&commit)
            || gates::untested(sys, graph, reach, subject, &commit)
                .await?
                .is_empty()
        {
            return Ok(Desired::Auto { commit });
        }
    }
    Ok(Desired::Nothing {
        reason: "no commit of the project passes its checks yet".to_owned(),
    })
}
