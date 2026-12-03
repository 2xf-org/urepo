//! The gates of a release: step 3 of the reconciler.
//!
//! A gate is absent when its key is absent, except *checks*, which always
//! applies. `approvals`, `approvers` and `window` come from the main branch.
//! An `override` waives *after*, *window* or *contract*; *checks* and *approvals* cannot
//! be waived. *Contract* is evaluated over the bound projects together, in
//! `contracts::contract_hashes` and `contracts::joint_plan`.

use std::fmt::{self, Display};

use serde::Serialize;
use urepo_sys::Sys;

use crate::error::Error;
use crate::graph::Graph;
use crate::model::{Commit, Gate};
use crate::release::capabilities::capabilities::Reach;
use crate::release::gates::main_settings::MainSettings;
use crate::release::gates::{after, approvals, checks, window};
use crate::release::reconciler::desired::Desired;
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
    /// It is configured and passes.
    Passed,
    /// It is configured and fails, so the release is held.
    Held,
    /// The request's `override` waives it.
    Waived,
    /// Its key is absent, so it does not apply.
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
    pub(crate) fn new(gate: Gate, state: GateState, reason: impl Into<String>) -> Self {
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

/// Evaluates the single-project release gates (*checks*, *after*, *window*,
/// and *approvals*) for `subject` at `target`. `desired` is what the main
/// branch asks for, carrying waivers and the release pull request; `main` is
/// the head of the main branch. *Contract* spans bound projects together and
/// is evaluated by `contracts::joint_plan`.
pub(crate) async fn own_gates(
    sys: &dyn Sys,
    graph: &Graph,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    desired: &Desired,
    target: &Commit,
    main: &Commit,
) -> Result<Vec<GateReport>, Error> {
    let untested = checks::untested(sys, graph, capabilities, subject, target).await?;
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
            format!("no trusted records for {target} of {}", names.join(", ")),
        )
    };
    let after = after::evaluate(sys, graph, capabilities, subject, desired, target).await?;
    let settings = if subject.environment.auto && subject.table.gates.window.is_none() {
        None
    } else {
        MainSettings::read(sys, capabilities, subject, main).await?
    };
    let window = window::evaluate(sys, subject, desired, settings.as_ref());
    let approvals = approvals::evaluate(
        sys,
        capabilities,
        subject,
        desired,
        target,
        settings.as_ref(),
    )
    .await?;
    Ok(vec![checks, after, window, approvals])
}

/// The report of `gate` when the request waives it.
pub(crate) fn waived(gate: Gate, desired: &Desired) -> Option<GateReport> {
    if !desired.overrides().contains(&gate) {
        return None;
    }
    let reason = match desired {
        Desired::Requested(requested) => requested.record.reason.clone().unwrap_or_default(),
        Desired::Auto { .. } | Desired::Nothing { .. } => String::new(),
    };
    Some(GateReport::new(gate, GateState::Waived, reason))
}

pub(super) fn no_table_on_main(subject: &Subject<'_>) -> String {
    format!(
        "the main branch has no [release.{}] table for {}",
        subject.environment.name, subject.project.name
    )
}
