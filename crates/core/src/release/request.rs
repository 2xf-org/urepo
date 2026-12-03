//! A request: one dispatch of the release workflow, whose inputs the run's
//! name writes.

use serde::Serialize;

use crate::model::{Commit, Gate, ReleaseAddress};

/// What one dispatch of the release workflow asks for: its inputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseInputs {
    /// The release.
    pub address: ReleaseAddress,
    /// The commit to release.
    pub commit: Commit,
    /// The gate the request waives, and why.
    #[serde(rename = "override")]
    pub waiver: Option<Waiver>,
}

/// A gate a request waives, and why: `--override` and `--reason`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Waiver {
    /// The gate, which [`Gate::waivable`] allows.
    pub gate: Gate,
    /// Why, never blank.
    pub reason: String,
}

/// A request as a run of the release workflow holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Request {
    /// What it asks for.
    pub inputs: ReleaseInputs,
    /// The account that dispatched the run.
    pub actor: String,
    /// The run's identifier.
    pub run: u64,
}

impl ReleaseInputs {
    /// The run's name, as the release workflow's `run-name` writes it from
    /// the same inputs: `release <project>@<environment> <commit>`, then
    /// ` override <gate> because <reason>` when the request waives a gate.
    #[must_use]
    pub fn run_name(&self) -> String {
        let mut name = format!("release {} {}", self.address, self.commit);
        if let Some(waiver) = &self.waiver {
            name.push_str(&format!(
                " override {} because {}",
                waiver.gate, waiver.reason
            ));
        }
        name
    }

    /// Reads a run's name back into what it asks, or `None` for any name
    /// [`run_name`](Self::run_name) does not write, such as the name of a run
    /// another event started, or of one that waives a gate that cannot be
    /// waived or gives no reason.
    #[must_use]
    pub fn from_run_name(name: &str) -> Option<Self> {
        let rest = name.strip_prefix("release ")?;
        let (address, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let (commit, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let waiver = if rest.is_empty() {
            None
        } else {
            let rest = rest.strip_prefix("override ")?;
            let (gate, reason) = rest.split_once(" because ")?;
            let gate: Gate = gate.parse().ok()?;
            let reason = reason.trim();
            if !gate.waivable() || reason.is_empty() {
                return None;
            }
            Some(Waiver {
                gate,
                reason: reason.to_owned(),
            })
        };
        Some(Self {
            address: address.parse().ok()?,
            commit: commit.parse().ok()?,
            waiver,
        })
    }

    /// The inputs as a dispatch of the release workflow sends them: every
    /// value a string, and `override` and `reason` only when the request
    /// waives a gate.
    #[must_use]
    pub fn to_dispatch(&self) -> serde_json::Value {
        let mut inputs = serde_json::json!({
            "project": self.address.project.as_str(),
            "environment": self.address.environment.as_str(),
            "commit": self.commit.as_str(),
        });
        if let Some(waiver) = &self.waiver {
            inputs["override"] = waiver.gate.as_str().into();
            inputs["reason"] = waiver.reason.clone().into();
        }
        inputs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(waiver: Option<Waiver>) -> ReleaseInputs {
        ReleaseInputs {
            address: "hub/api@prod".parse().unwrap(),
            commit: "7c1e0d4a9b1f".parse().unwrap(),
            waiver,
        }
    }

    #[test]
    fn a_run_name_reads_back_what_it_writes() {
        let plain = inputs(None);
        assert_eq!(plain.run_name(), "release hub/api@prod 7c1e0d4a9b1f");
        assert_eq!(ReleaseInputs::from_run_name(&plain.run_name()), Some(plain));
        let waived = inputs(Some(Waiver {
            gate: Gate::After,
            reason: "qa is down, hotfix".to_owned(),
        }));
        assert_eq!(
            waived.run_name(),
            "release hub/api@prod 7c1e0d4a9b1f override after because qa is down, hotfix"
        );
        assert_eq!(
            ReleaseInputs::from_run_name(&waived.run_name()),
            Some(waived)
        );
    }

    #[test]
    fn a_name_that_asks_for_no_valid_request_reads_as_none() {
        for name in [
            "release",
            "Release on push",
            "release hub@prod",
            "release hub prod 7c1e0d4a",
            "release hub@prod 7c1e0d4a extra",
            "release hub@prod 7c1e0d4a override after because ",
            "release hub@prod 7c1e0d4a override checks because it is late",
            "release hub@prod 7c1e0d4a override after",
        ] {
            assert_eq!(ReleaseInputs::from_run_name(name), None, "{name}");
        }
    }

    #[test]
    fn a_dispatch_sends_a_waiver_only_when_there_is_one() {
        assert_eq!(
            inputs(None).to_dispatch(),
            serde_json::json!({"project": "hub/api", "environment": "prod", "commit": "7c1e0d4a9b1f"})
        );
        let waived = inputs(Some(Waiver {
            gate: Gate::After,
            reason: "hotfix".to_owned(),
        }));
        assert_eq!(waived.to_dispatch()["override"], "after");
        assert_eq!(waived.to_dispatch()["reason"], "hotfix");
    }
}
