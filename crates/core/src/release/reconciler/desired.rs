//! The desired commit of a release: step 1 of the reconciler.

use std::path::PathBuf;

use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::gates::checks;
use crate::release::reconciler::live::Live;
use crate::release::release_error::ReleaseError;
use crate::release::requests::read::{self, Requested};
use crate::release::subject::{self, Subject};

/// What a release should make live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Desired {
    /// The newest request that a run of the release workflow recorded sets
    /// the commit.
    Requested(Box<Requested>),
    /// An automatic environment takes the newest commit of its source branch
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
            Self::Requested(requested) => Some(&requested.record.commit),
            Self::Auto { commit } => Some(commit),
            Self::Nothing { .. } => None,
        }
    }

    /// The gates the request waives.
    pub(crate) fn overrides(&self) -> &[Gate] {
        match self {
            Self::Requested(requested) => &requested.record.overrides,
            Self::Auto { .. } | Self::Nothing { .. } => &[],
        }
    }

    /// The desired commit of `subject`: the newest recorded request, or in an
    /// automatic environment the newest passing commit up to `main`, the head
    /// of the main branch. `lives` are the instances' live commits, which
    /// bound how far back an automatic environment looks.
    pub(crate) async fn read(
        sys: &dyn Sys,
        graph: &Graph,
        capabilities: Reach<'_>,
        subject: &Subject<'_>,
        main: &Commit,
        lives: &[Live],
    ) -> Result<Self, Error> {
        if subject.environment.auto {
            return Ok(automatic(sys, graph, capabilities, subject, main, lives).await?);
        }
        let main_branch = subject::main_branch(graph)?;
        Ok(
            match read::newest(sys, capabilities.github, subject, main_branch).await? {
                Some(requested) => Self::Requested(Box::new(requested)),
                None => Self::Nothing {
                    reason: format!("no request for {} is recorded", subject.address()),
                },
            },
        )
    }
}

/// The newest commit up to `main` that changes the project or a dependency
/// and passes its checks. The search stops at a commit live on every
/// instance, so a failing commit never rolls an environment back.
pub(crate) async fn automatic(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    main: &Commit,
    lives: &[Live],
) -> Result<Desired, ReleaseError> {
    let folders: Vec<PathBuf> = subject.folders(graph);
    let commits = capabilities
        .history
        .commits(sys, None, main, &folders)
        .await?;
    for commit in commits {
        let live_everywhere = lives
            .iter()
            .all(|live| live.commit.as_ref() == Some(&commit));
        if live_everywhere
            || checks::untested(sys, graph, capabilities, subject, &commit)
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
