//! The gates of a release: *checks* and *after*.
//!
//! *Checks* always applies. *After* is absent when the release follows no
//! environment, and a request may waive it with a reason.

use std::fmt::{self, Display};

use serde::Serialize;
use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::{Commit, Gate, ProjectName};
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::forge::ReleaseState;
use crate::release::reconciler::desired::Desired;
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// The state of one gate for one release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GateReport {
    /// The gate.
    pub gate: Gate,
    /// Whether it passes.
    pub state: GateState,
    /// Why, in a sentence for the report.
    pub reason: String,
}

/// Whether a gate lets a release through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GateState {
    /// It applies and passes.
    Passed,
    /// It applies and fails, so the release is held.
    Held,
    /// The request waives it.
    Waived,
    /// It does not apply.
    Absent,
}

/// What the gate does to the release, as a report's column says it.
impl Display for GateState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Passed => "passes",
            Self::Held => "holds",
            Self::Waived => "waived",
            Self::Absent => "absent",
        })
    }
}

impl GateReport {
    fn new(gate: Gate, state: GateState, reason: impl Into<String>) -> Self {
        Self {
            gate,
            state,
            reason: reason.into(),
        }
    }

    /// Whether the gate holds the release.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.state == GateState::Held
    }
}

/// The gates of a release at one target.
pub(crate) struct Gated {
    /// *Checks*, then *after*.
    pub(crate) gates: Vec<GateReport>,
}

impl Gated {
    /// The first gate that holds the release, if any.
    pub(crate) fn held_by(&self) -> Option<&GateReport> {
        self.gates.iter().find(|gate| gate.holds())
    }
}

/// Evaluates both gates of `subject` at `target`. `desired` carries the
/// request's waiver.
pub(crate) async fn evaluate(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    desired: &Desired,
    target: &Commit,
) -> Result<Gated, ReleaseError> {
    let untested = untested(sys, graph, reach, subject, target).await?;
    let checks = if untested.is_empty() {
        GateReport::new(
            Gate::Checks,
            GateState::Passed,
            format!("every task has a trusted record for {target}"),
        )
    } else {
        let names: Vec<String> = untested.iter().map(ToString::to_string).collect();
        GateReport::new(
            Gate::Checks,
            GateState::Held,
            format!(
                "no trusted records for {target} of {}: its tasks must pass on the main branch \
                 first",
                names.join(", ")
            ),
        )
    };
    let after = after(sys, graph, reach, subject, desired, target).await?;
    Ok(Gated {
        gates: vec![checks, after],
    })
}

/// The projects that `subject` ships (see [`Graph::covered`]) and that lack
/// trusted records for `commit`.
pub(crate) async fn untested(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    commit: &Commit,
) -> Result<Vec<ProjectName>, ReleaseError> {
    // The project comes first: its answer reads the records of every
    // project it ships at once, so the others reuse them.
    let own = &subject.project.name;
    let mut covered = graph.covered(own);
    covered.remove(own);
    let mut untested = Vec::new();
    for project in std::iter::once(own).chain(covered) {
        if !reach.trusted.tested(sys, project, commit).await? {
            untested.push(project.clone());
        }
    }
    Ok(untested)
}

/// The gate *after*: a deployment of the target in the preceding environment
/// has the status *success*, so the target is live there or was before.
async fn after(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    desired: &Desired,
    target: &Commit,
) -> Result<GateReport, ReleaseError> {
    let Some(before) = subject.preceding_release(graph) else {
        return Ok(GateReport::new(
            Gate::After,
            GateState::Absent,
            format!("{} follows no environment", subject.address()),
        ));
    };
    if let Some(waiver) = desired.waiver(Gate::After) {
        return Ok(GateReport::new(
            Gate::After,
            GateState::Waived,
            waiver.reason.clone(),
        ));
    }
    let before = match before {
        Ok(before) => before,
        Err(preceding) => {
            return Ok(GateReport::new(
                Gate::After,
                GateState::Held,
                format!(
                    "{} takes no part in {preceding}; set `after` in its release table to an \
                     environment it takes part in, or to `false` to follow none",
                    subject.project.name
                ),
            ));
        }
    };
    let preceding = &before.environment.name;
    let released = reach
        .forge
        .releases(sys, preceding, &before.project.name, Some(target))
        .await?;
    let was_live = released
        .iter()
        .any(|release| release.state == Some(ReleaseState::Success));
    Ok(if was_live {
        GateReport::new(
            Gate::After,
            GateState::Passed,
            format!("{target} is or was live in {preceding}"),
        )
    } else {
        GateReport::new(
            Gate::After,
            GateState::Held,
            format!(
                "{target} was never live in {preceding}: release {project}@{preceding} first \
                 (urepo release request {project}@{preceding} --commit {target})",
                project = before.project.name
            ),
        )
    })
}
