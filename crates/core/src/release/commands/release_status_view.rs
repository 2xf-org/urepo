//! `urepo release status [project]`: per project and environment, what is
//! live, how far it is behind the main branch, what is desired, who asked
//! for it, and what holds it.

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::{Error, Exits};
use crate::graph::Graph;
use crate::model::{Commit, EnvironmentName, Project, ProjectName, relative_path};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::gates;
use crate::release::reconciler::hold::{self, Hold};
use crate::release::reconciler::survey::{self, Survey};
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;
use crate::session::Session;

/// The view of `urepo release status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseStatusView {
    /// The version of the view.
    pub v: u32,
    /// One row per project and environment it takes part in, by project and
    /// then in chain order.
    pub rows: Vec<ReleaseStatusRow>,
}

/// One project in one environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseStatusRow {
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The commit live.
    pub live: Option<Commit>,
    /// How many commits of the main branch after the live commit change the
    /// project or a project it depends on: 0 when the live commit has all of
    /// them, and `None` when nothing is live.
    pub behind: Option<usize>,
    /// The projects it depends on that those commits change.
    pub changed: Vec<ProjectName>,
    /// The commit desired.
    pub desired: Option<Commit>,
    /// The account that requested the desired commit, when a request set it.
    pub requested_by: Option<String>,
    /// What holds the release, when the desired commit is not live: the
    /// first gate that holds it, or a failed attempt at the desired commit.
    pub held_by: Option<Hold>,
    /// Why nothing is desired, when nothing is.
    pub reason: Option<String>,
}

impl ReleaseStatusRow {
    /// The `behind` column: the count, then in parentheses the projects it
    /// depends on that the commits change, such as `2 (shared)`. Empty when
    /// nothing is live.
    #[must_use]
    pub fn behind_text(&self) -> String {
        let Some(behind) = self.behind else {
            return String::new();
        };
        if self.changed.is_empty() {
            return behind.to_string();
        }
        let changed: Vec<&str> = self.changed.iter().map(ProjectName::as_str).collect();
        format!("{behind} ({})", changed.join(", "))
    }
}

/// The status of every release of `projects`.
///
/// # Errors
///
/// When the forge, the history or the store fails to answer.
pub async fn status(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    projects: &[&Project],
) -> Result<ReleaseStatusView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let main = survey::main_head(sys, graph, reach).await?;
    let mut rows = Vec::new();
    for project in projects {
        for subject in Subject::of_project(graph, project) {
            rows.push(row(sys, graph, reach, &subject, &main).await?);
        }
    }
    Ok(ReleaseStatusView { v: 1, rows })
}

/// The status of the release of `subject`, with `main` the head of the main
/// branch.
pub(super) async fn row(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    main: &Commit,
) -> Result<ReleaseStatusRow, ReleaseError> {
    let survey = Survey::take(sys, graph, reach, subject, main).await?;
    let held_by = match survey.pending() {
        Some(target) => {
            let gated =
                gates::evaluate(sys, graph, reach, subject, &survey.desired, target).await?;
            hold::held_by(sys, reach, subject, &survey.desired, target, &gated).await?
        }
        None => None,
    };
    let (behind, changed) = match &survey.live {
        Some(live) => {
            let (behind, changed) = behind(sys, graph, reach, subject, live, main).await?;
            (Some(behind), changed)
        }
        None => (None, Vec::new()),
    };
    Ok(ReleaseStatusRow {
        project: subject.project.name.clone(),
        environment: subject.environment.name.clone(),
        behind,
        changed,
        requested_by: survey
            .desired
            .request()
            .map(|request| request.actor.clone()),
        desired: survey.desired.commit().cloned(),
        reason: match &survey.desired {
            Desired::Nothing { reason } => Some(reason.clone()),
            Desired::Requested { .. } | Desired::Auto { .. } => None,
        },
        live: survey.live,
        held_by,
    })
}

/// How many commits after `live` up to `main` change a project that
/// `subject` ships, and which of those projects outside its folder they
/// change, read from the history of the checkout.
async fn behind(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    live: &Commit,
    main: &Commit,
) -> Result<(usize, Vec<ProjectName>), ReleaseError> {
    let folders = subject.folders(graph);
    let commits = reach
        .history
        .commits(sys, Some(live), main, &folders)
        .await?;
    let mut changed = Vec::new();
    if !commits.is_empty() {
        let own = relative_path::slashed(&subject.project.folder);
        for name in graph.covered(&subject.project.name) {
            let Some(shipped) = graph.project(name) else {
                continue;
            };
            if relative_path::inside(&relative_path::slashed(&shipped.folder), &own) {
                continue;
            }
            let folder = [shipped.folder.clone()];
            let theirs = reach
                .history
                .commits(sys, Some(live), main, &folder)
                .await?;
            if !theirs.is_empty() {
                changed.push(name.clone());
            }
        }
    }
    Ok((commits.len(), changed))
}

impl Exits for ReleaseStatusView {}
