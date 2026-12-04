//! `urepo release status [project]`: per project and environment, what is
//! live, what is desired, who asked for it, and what holds it.

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::model::{Commit, EnvironmentName, Project, ProjectName};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::reconciler::gates;
use crate::release::reconciler::hold::{self, Hold};
use crate::release::reconciler::survey::{self, Survey};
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
    /// The commit desired.
    pub desired: Option<Commit>,
    /// The account that requested the desired commit, when a request set it.
    pub requested_by: Option<String>,
    /// What holds the release, when the desired commit is not live: the
    /// first gate that holds it, or a failed attempt at the desired commit.
    pub held_by: Option<Hold>,
}

/// The status of every release of `projects`.
///
/// # Errors
///
/// When GitHub, the history or the store fails to answer.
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
            let survey = Survey::take(sys, graph, reach, &subject, &main).await?;
            let held_by = match survey.pending() {
                Some(target) => {
                    let gated =
                        gates::evaluate(sys, graph, reach, &subject, &survey.desired, target)
                            .await?;
                    hold::held_by(sys, reach, &subject, &survey.desired, target, &gated).await?
                }
                None => None,
            };
            rows.push(ReleaseStatusRow {
                project: project.name.clone(),
                environment: subject.environment.name.clone(),
                requested_by: survey
                    .desired
                    .request()
                    .map(|request| request.actor.clone()),
                desired: survey.desired.commit().cloned(),
                live: survey.live,
                held_by,
            });
        }
    }
    Ok(ReleaseStatusView { v: 1, rows })
}

impl Exits for ReleaseStatusView {}
