//! What holds a release whose desired commit is not live: a gate, or a
//! failed attempt at that commit.

use std::fmt::{self, Display};

use serde::Serialize;
use urepo_sys::Sys;

use crate::model::Commit;
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::github::{PastRelease, ReleaseState};
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::gates::{GateReport, Gated};
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// What holds a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Hold {
    /// A gate holds it.
    Gate(GateReport),
    /// The newest attempt at the desired commit failed, and no newer request
    /// asks for that commit.
    FailedAttempt(PastRelease),
}

impl Hold {
    /// Why it holds the release, in a sentence for the report.
    #[must_use]
    pub fn reason(&self) -> String {
        match self {
            Self::Gate(gate) => gate.reason.clone(),
            Self::FailedAttempt(attempt) => {
                let retry = match attempt.request {
                    Some(_) => "request it again",
                    None => "push a newer commit of the project",
                };
                format!(
                    "the last attempt to release {} failed (deployment {}); {retry}",
                    attempt.commit, attempt.id
                )
            }
        }
    }
}

/// What holds the release, as a report's column says it: the gate's name,
/// or `failed attempt`.
impl Display for Hold {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gate(gate) => gate.gate.fmt(formatter),
            Self::FailedAttempt(_) => formatter.write_str("failed attempt"),
        }
    }
}

/// What holds the release of `subject` at `target`, the desired commit: the
/// first gate of `gated` that holds it, or else the newest attempt at
/// `target` when that attempt failed for the request that `desired` carries,
/// or for no request in an automatic environment.
pub(crate) async fn held_by(
    sys: &dyn Sys,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    desired: &Desired,
    target: &Commit,
    gated: &Gated,
) -> Result<Option<Hold>, ReleaseError> {
    if let Some(gate) = gated.held_by() {
        return Ok(Some(Hold::Gate(gate.clone())));
    }
    let attempts = reach
        .github
        .releases(
            sys,
            &subject.environment.name,
            &subject.project.name,
            Some(target),
        )
        .await?;
    let request = desired.request().map(|request| request.run);
    Ok(attempts
        .into_iter()
        .next()
        .filter(|newest| newest.state == Some(ReleaseState::Failure) && newest.request == request)
        .map(Hold::FailedAttempt))
}
