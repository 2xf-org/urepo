//! A release record: what one dispatch of the release workflow asked, as the run's `request` job
//! writes it in a deployment's payload, and the run name that the workflow gives the same dispatch.

use std::collections::BTreeSet;
use std::fmt::{self, Display};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::model::{Commit, EnvironmentName, Gate, NameError, ProjectName, ReleaseAddress};

/// The deployment task of a record that asks for a release.
pub const REQUEST_TASK: &str = "urepo:request";

/// The deployment task of a record that approves one.
pub const APPROVE_TASK: &str = "urepo:approve";

/// What a dispatch of the release workflow asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Release a commit.
    Request,
    /// Approve the newest request.
    Approve,
}

impl Action {
    /// The deployment task its records carry.
    #[must_use]
    pub const fn task(self) -> &'static str {
        match self {
            Self::Request => REQUEST_TASK,
            Self::Approve => APPROVE_TASK,
        }
    }

    /// The action as the workflow's `action` input writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Approve => "approve",
        }
    }
}

impl Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for Action {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        match text {
            "request" => Ok(Self::Request),
            "approve" => Ok(Self::Approve),
            _ => Err(NameError::new(
                text,
                "action",
                "an action is `request` or `approve`",
            )),
        }
    }
}

/// One record of one project, written by the `request` job of the release workflow on the main
/// branch: a request for a commit, or an approval of a request.
///
/// A dispatch names a lead `project` and, for a release that moves projects bound by a contract,
/// its partners in `with`; it writes one record for each of them, `member`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// A request or an approval.
    pub action: Action,
    /// The project the dispatch named.
    pub project: ProjectName,
    /// The partners the dispatch named beside it.
    #[serde(default)]
    pub with: Vec<ProjectName>,
    /// The project this record is for: `project` or one of `with`.
    pub member: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// The commit requested, or the commit of the request approved.
    pub commit: Commit,
    /// The gates the request waives.
    #[serde(rename = "override", default)]
    pub overrides: Vec<Gate>,
    /// Why it waives them.
    #[serde(default)]
    pub reason: Option<String>,
    /// The account that dispatched the run.
    pub actor: String,
    /// The run that wrote the record.
    pub run: u64,
    /// For an approval, the run of the request it approves.
    #[serde(default)]
    pub request: Option<u64>,
}

impl Record {
    /// The address of the release the record is for.
    #[must_use]
    pub fn address(&self) -> ReleaseAddress {
        ReleaseAddress {
            project: self.member.clone(),
            environment: self.environment.clone(),
        }
    }

    /// The name the release workflow gives the run that writes this record, from the same inputs:
    /// `<action> <project>@<environment> <commit>`, then ` with <a,b>` and ` override <gates>`
    /// when the dispatch names any.
    #[must_use]
    pub fn run_name(&self) -> String {
        run_name(
            self.action,
            &self.project,
            &self.environment,
            &self.commit,
            &self.with,
            &self.overrides,
        )
    }

    /// Whether `name`, a run's name, asks for what this record says: the same action, lead,
    /// environment and commit, the same partners and the same waived gates in any order.
    #[must_use]
    pub fn named_by(&self, name: &str) -> bool {
        let Some(named) = RunName::parse(name) else {
            return false;
        };
        let with: BTreeSet<&ProjectName> = self.with.iter().collect();
        let overrides: BTreeSet<Gate> = self.overrides.iter().copied().collect();
        named.action == self.action
            && named.project == self.project
            && named.environment == self.environment
            && named.commit == self.commit
            && named.with.iter().collect::<BTreeSet<_>>() == with
            && named.overrides.iter().copied().collect::<BTreeSet<_>>() == overrides
            && (self.member == self.project || with.contains(&self.member))
    }
}

/// The run name of a dispatch, as [`Record::run_name`] writes it.
#[must_use]
pub fn run_name(
    action: Action,
    project: &ProjectName,
    environment: &EnvironmentName,
    commit: &Commit,
    with: &[ProjectName],
    overrides: &[Gate],
) -> String {
    let mut name = format!("{action} {project}@{environment} {commit}");
    if !with.is_empty() {
        let partners: Vec<String> = with.iter().map(ToString::to_string).collect();
        name.push_str(&format!(" with {}", partners.join(",")));
    }
    if !overrides.is_empty() {
        let gates: Vec<&str> = overrides.iter().map(|gate| gate.as_str()).collect();
        name.push_str(&format!(" override {}", gates.join(",")));
    }
    name
}

/// A run's name read back into what it asks.
struct RunName {
    action: Action,
    project: ProjectName,
    environment: EnvironmentName,
    commit: Commit,
    with: Vec<ProjectName>,
    overrides: Vec<Gate>,
}

impl RunName {
    /// Reads a name [`run_name`] writes, or `None` for any other text.
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split(' ');
        let action = words.next()?.parse().ok()?;
        let address: ReleaseAddress = words.next()?.parse().ok()?;
        let commit = words.next()?.parse().ok()?;
        let mut named = Self {
            action,
            project: address.project,
            environment: address.environment,
            commit,
            with: Vec::new(),
            overrides: Vec::new(),
        };
        let mut seen_with = false;
        let mut seen_override = false;
        while let Some(word) = words.next() {
            let list = words.next()?;
            match word {
                "with" if !seen_with && !seen_override => {
                    seen_with = true;
                    named.with = list
                        .split(',')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?;
                }
                "override" if !seen_override => {
                    seen_override = true;
                    named.overrides = list
                        .split(',')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?;
                }
                _ => return None,
            }
        }
        Some(named)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(with: &[&str], overrides: &[Gate]) -> Record {
        Record {
            action: Action::Request,
            project: "ledger".parse().unwrap(),
            with: with.iter().map(|name| name.parse().unwrap()).collect(),
            member: "ledger".parse().unwrap(),
            environment: "prod".parse().unwrap(),
            commit: "7c1e0d4a9b1f".parse().unwrap(),
            overrides: overrides.to_vec(),
            reason: None,
            actor: "mara".to_owned(),
            run: 41,
            request: None,
        }
    }

    #[test]
    fn a_record_is_named_by_the_run_name_it_writes() {
        let plain = record(&[], &[]);
        assert_eq!(plain.run_name(), "request ledger@prod 7c1e0d4a9b1f");
        assert!(plain.named_by(&plain.run_name()));
        let joint = record(&["gateway", "hub/api"], &[Gate::Window, Gate::After]);
        assert_eq!(
            joint.run_name(),
            "request ledger@prod 7c1e0d4a9b1f with gateway,hub/api override window,after"
        );
        assert!(joint.named_by(
            "request ledger@prod 7c1e0d4a9b1f with hub/api,gateway override after,window"
        ));
    }

    #[test]
    fn a_record_is_not_named_by_a_run_that_asked_for_something_else() {
        let joint = record(&["gateway"], &[Gate::Window]);
        for name in [
            "request ledger@prod 7c1e0d4a9b1f with gateway",
            "request ledger@prod 7c1e0d4a9b1f override window",
            "approve ledger@prod 7c1e0d4a9b1f with gateway override window",
            "request ledger@qa 7c1e0d4a9b1f with gateway override window",
            "request ledger@prod 0000000a9b1f with gateway override window",
            "request ledger@prod 7c1e0d4a9b1f with gateway override window extra",
            "request ledger@prod 7c1e0d4a9b1f override window with gateway",
            "Release on push",
        ] {
            assert!(!joint.named_by(name), "{name}");
        }
        let mut stranger = joint.clone();
        stranger.member = "billing".parse().unwrap();
        assert!(!stranger.named_by(&joint.run_name()));
    }

    #[test]
    fn a_record_reads_back_what_it_writes() {
        let joint = record(&["gateway"], &[Gate::Window]);
        let json = serde_json::to_value(&joint).unwrap();
        assert_eq!(json["action"], "request");
        assert_eq!(json["override"], serde_json::json!(["window"]));
        assert_eq!(serde_json::from_value::<Record>(json).unwrap(), joint);
    }
}
