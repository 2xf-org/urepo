//! The gates of a release: *checks* and *after*.
//!
//! *Checks* always applies. *After* is absent when the release follows no
//! environment, and a request may waive it with a reason.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde::Serialize;
use urepo_sys::Sys;

use crate::graph::Graph;
use crate::model::{Commit, Gate, ImageName, ProjectName};
use crate::release::capabilities::capabilities::Reach;
use crate::release::reconciler::desired::Desired;
use crate::release::reconciler::table_commands;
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

/// The gates of a release at one target, and the trusted digest of every
/// image its `apply` passes on.
pub(crate) struct Gated {
    /// *Checks*, then *after*.
    pub(crate) gates: Vec<GateReport>,
    /// The digest of each image, when *checks* found them all.
    pub(crate) images: BTreeMap<ImageName, String>,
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
    let mut images = BTreeMap::new();
    let checks = if untested.is_empty() {
        match table_commands::digests(sys, reach, subject, target).await? {
            Ok(digests) => {
                images = digests;
                GateReport::new(
                    Gate::Checks,
                    GateState::Passed,
                    format!("every task has a trusted record for {target}"),
                )
            }
            Err(reason) => GateReport::new(Gate::Checks, GateState::Held, reason),
        }
    } else {
        let names: Vec<String> = untested.iter().map(ToString::to_string).collect();
        GateReport::new(
            Gate::Checks,
            GateState::Held,
            format!("no trusted records for {target} of {}", names.join(", ")),
        )
    };
    let after = after(sys, graph, reach, subject, desired, target).await?;
    Ok(Gated {
        gates: vec![checks, after],
        images,
    })
}

/// The projects among `subject`'s project and those it depends on that lack
/// trusted records for `commit`.
pub(crate) async fn untested(
    sys: &dyn Sys,
    graph: &Graph,
    reach: Reach<'_>,
    subject: &Subject<'_>,
    commit: &Commit,
) -> Result<Vec<ProjectName>, ReleaseError> {
    let mut projects: Vec<&ProjectName> = vec![&subject.project.name];
    projects.extend(graph.dependencies(&subject.project.name));
    let mut untested = Vec::new();
    for project in projects {
        if !reach.trusted.tested(sys, project, commit).await? {
            untested.push(project.clone());
        }
    }
    Ok(untested)
}

/// The gate *after*: the target is live in the preceding environment.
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
    let live = reach
        .github
        .live_commit(sys, preceding, &before.project.name)
        .await?;
    Ok(if live.as_ref() == Some(target) {
        GateReport::new(
            Gate::After,
            GateState::Passed,
            format!("{target} is live in {preceding}"),
        )
    } else {
        GateReport::new(
            Gate::After,
            GateState::Held,
            format!("{target} is not live in {preceding}"),
        )
    })
}
