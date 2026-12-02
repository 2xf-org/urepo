//! The desired commit of a release: step 1 of the reconciler.

use std::path::PathBuf;
use std::slice;

use urepo_sys::Sys;

use crate::config::{ConfigError, FileProblems, ReleaseFile};
use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::gates::checks;
use crate::release::reconciler::live::Live;
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// What a release should make live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Desired {
    /// The release file on the main branch sets the commit.
    File {
        /// The file.
        file: ReleaseFile,
        /// The commit of the main branch that last changed the file, which a
        /// pull request merged.
        merged: Commit,
    },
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
            Self::File { file, .. } => Some(&file.commit),
            Self::Auto { commit } => Some(commit),
            Self::Nothing { .. } => None,
        }
    }

    /// The gates the release file waives.
    pub(crate) fn overrides(&self) -> &[Gate] {
        match self {
            Self::File { file, .. } => file.overrides.as_deref().unwrap_or_default(),
            Self::Auto { .. } | Self::Nothing { .. } => &[],
        }
    }

    /// The desired commit of `subject`, read from `main`, the head of the
    /// main branch. `lives` are the instances' live commits, which bound how
    /// far back an automatic environment looks.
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
        let path = subject.file_path();
        let Some(text) = capabilities.history.file(sys, main, &path).await? else {
            return Ok(Self::Nothing {
                reason: format!("the main branch has no {}", path.display()),
            });
        };
        let file = ReleaseFile::parse(
            &text,
            subject.environment.name.clone(),
            subject.project.name.clone(),
        )
        .map_err(|problems| ConfigError::Problems {
            files: vec![FileProblems {
                path: path.clone(),
                problems,
            }],
        })?;
        let changes = capabilities
            .history
            .commits(sys, None, main, slice::from_ref(&path))
            .await?;
        let merged = changes
            .into_iter()
            .next()
            .ok_or_else(|| ReleaseError::History {
                reason: format!("no commit of the main branch adds {}", path.display()),
            })?;
        Ok(Self::File { file, merged })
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
