//! The desired commit of a release.

use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::Commit;
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::forge::ReleaseState;
use crate::release::reconciler::gates;
use crate::release::release_error::ReleaseError;
use crate::release::request::Request;
use crate::release::subject::{self, Subject};

/// What a release should make live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Desired {
    /// The newest request sets the commit: the one that was its target when
    /// it was made.
    Requested {
        /// The request.
        request: Box<Request>,
        /// Its commit.
        commit: Commit,
    },
    /// An automatic environment takes the newest commit of the main branch
    /// that changes a project the release ships and passes its checks.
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
        when_requested(sys, graph, reach, subject, request, live).await
    }
}

/// What `request` desires for `subject`: the commit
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

/// The newest commit up to `main` that changes a project the release ships
/// and passes its checks. The search stops at `live`, which stays desired
/// when no newer commit passes, so a failing commit never rolls an
/// environment back. With nothing live, only the newest such commit counts.
pub(crate) async fn automatic(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    main: &Commit,
    live: Option<&Commit>,
) -> Result<Desired, ReleaseError> {
    let folders = subject.folders(graph);
    let commits = reach.history.commits(sys, live, main, &folders).await?;
    // Each candidate checks out its tree to read its records. With nothing
    // live, only the newest commit is a candidate, so the search never walks
    // the whole history.
    let candidates = if live.is_some() { commits.len() } else { 1 };
    for commit in commits.into_iter().take(candidates) {
        if gates::untested(sys, graph, reach, subject, &commit)
            .await?
            .is_empty()
        {
            return Ok(Desired::Auto { commit });
        }
    }
    Ok(match live {
        Some(live) => Desired::Auto {
            commit: live.clone(),
        },
        None => Desired::Nothing {
            reason: "the newest commit of the project does not pass its checks yet".to_owned(),
        },
    })
}
