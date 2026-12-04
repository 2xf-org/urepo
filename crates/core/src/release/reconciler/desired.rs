//! The desired commit of a release.

use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::forge::ReleaseState;
use crate::release::reconciler::gates;
use crate::release::release_error::ReleaseError;
use crate::release::request::{Request, Waiver};
use crate::release::subject::{self, Subject};

/// What a release should make live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Desired {
    /// The newest request sets the commit: the one it names, or the one its
    /// default was when it was made, as a full commit of the main branch.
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
            .ask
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
        let Some(request) = reach.forge.newest_request(sys, &address, branch).await? else {
            return Ok(Self::Nothing {
                reason: format!("no request for {address}"),
            });
        };
        let Some(named) = &request.ask.commit else {
            return when_requested(sys, graph, reach, subject, request, live).await;
        };
        Ok(match reach.history.on_branch(sys, named, branch).await? {
            Some(commit) => Self::Requested {
                request: Box::new(request),
                commit,
            },
            None => Self::Nothing {
                reason: format!(
                    "the newest request, {}, names {named}, which is not a commit of `{branch}`",
                    request.id
                ),
            },
        })
    }
}

/// What `request`, which names no commit, desires for `subject`: the commit
/// that was live in the preceding environment when the request was made, or,
/// in an environment that follows none, the newest commit up to the head the
/// main branch had then that changes the project and passes its checks.
/// Later releases to the preceding environment and later commits never move
/// it.
async fn when_requested(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    request: Request,
    live: Option<&Commit>,
) -> Result<Desired, ReleaseError> {
    let before = match subject.preceding_release(graph) {
        Some(Ok(before)) => before,
        Some(Err(preceding)) => {
            return Ok(Desired::Nothing {
                reason: format!("{} takes no part in {preceding}", subject.project.name),
            });
        }
        None => {
            return Ok(
                match automatic(sys, graph, reach, subject, &request.head, live).await? {
                    Desired::Auto { commit } => Desired::Requested {
                        request: Box::new(request),
                        commit,
                    },
                    nothing => nothing,
                },
            );
        }
    };
    let preceding = &before.environment.name;
    let released = reach
        .forge
        .releases(sys, preceding, &before.project.name, None)
        .await?;
    let was_live = released.into_iter().find(|release| {
        release.state == Some(ReleaseState::Success) && release.created <= request.created
    });
    Ok(match was_live {
        Some(release) => Desired::Requested {
            request: Box::new(request),
            commit: release.commit,
        },
        None => Desired::Nothing {
            reason: format!(
                "nothing was live in {preceding} when the newest request, {}, was made",
                request.id
            ),
        },
    })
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
