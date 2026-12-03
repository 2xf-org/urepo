//! GitHub's records, as releases read and write them.
//!
//! The `github` extension implements [`GitHub`] over GitHub's API; the core
//! names only what the release rules ask of it.

use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};
use urepo_sys::{BoxFuture, Sys, Timestamp};

use crate::model::{Commit, EnvironmentName, Gate, NameError, ProjectName};
use crate::release::release_error::ReleaseError;
use crate::release::requests::record::{Action, Record};

/// What a capability of a release returns: the answer, or why it failed.
pub type Answer<'call, T> = BoxFuture<'call, Result<T, ReleaseError>>;

/// GitHub, as the release protocol uses it: deployment records, the release
/// records that requests and approvals write, and the release workflow and its
/// runs.
///
/// A method that fails returns [`ReleaseError::GitHub`].
pub trait GitHub: Send + Sync {
    /// Every deployment record whose environment name is `environment`, such
    /// as `prod:hub` or `prod:portal:clinic-a`, in any order. Release records,
    /// which carry another task, are not among them.
    fn deployment_records<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
    ) -> Answer<'call, Vec<DeploymentRecord>>;

    /// Creates a deployment record of `commit` under the environment name
    /// `environment`, with the state *in progress*.
    fn create_deployment_record<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
        commit: &'call Commit,
    ) -> Answer<'call, DeploymentId>;

    /// Sets the state of a deployment record.
    fn set_deployment_state<'call>(
        &'call self,
        sys: &'call dyn Sys,
        record: DeploymentId,
        state: DeploymentState,
    ) -> Answer<'call, ()>;

    /// The head commit of `branch`.
    fn branch_head<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Answer<'call, Commit>;

    /// Whether `account` is a member of `team`, written `organization/team`.
    fn team_member<'call>(
        &'call self,
        sys: &'call dyn Sys,
        team: &'call str,
        account: &'call str,
    ) -> Answer<'call, bool>;

    /// Asks GitHub to run the release workflow with these inputs.
    fn dispatch_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        inputs: &'call ReleaseInputs,
    ) -> Answer<'call, ()>;

    /// Every release record whose environment name is `environment`, such as
    /// `prod:hub`, in any order: the deployments whose task is a request or an
    /// approval.
    fn release_records<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
    ) -> Answer<'call, Vec<ReleaseRecord>>;

    /// Writes `record` as a deployment of its commit under the environment
    /// name `environment`, with the task of its action.
    fn create_release_record<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
        record: &'call Record,
    ) -> Answer<'call, DeploymentId>;

    /// The run `run` of the release workflow, or `None` when no run of that
    /// workflow has the number.
    fn release_run<'call>(
        &'call self,
        sys: &'call dyn Sys,
        run: u64,
    ) -> Answer<'call, Option<ReleaseRun>>;
}

/// The identifier GitHub gives a deployment record. Later records have
/// greater identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct DeploymentId(pub u64);

impl Display for DeploymentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The state of a deployment record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentState {
    /// The instance is being released.
    InProgress,
    /// The instance runs the record's commit.
    Success,
    /// The release of the instance failed, or ended before it started.
    Failure,
}

/// Formats the deployment state as *in progress*, *success*, or *failure*.
impl Display for DeploymentState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InProgress => "in progress",
            Self::Success => "success",
            Self::Failure => "failure",
        })
    }
}

/// One deployment record: one release of one instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentRecord {
    /// Its identifier.
    pub id: DeploymentId,
    /// Its environment name, such as `prod:hub`.
    pub environment: String,
    /// The commit it releases.
    pub commit: Commit,
    /// Its latest state.
    pub state: DeploymentState,
    /// When its latest state was set.
    pub updated: Timestamp,
}

/// A release record as GitHub holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseRecord {
    /// The deployment's identifier.
    pub id: DeploymentId,
    /// The account that created the deployment.
    pub creator: String,
    /// When it was created.
    pub created: Timestamp,
    /// What its payload says, or `None` when the payload is not a record.
    pub record: Option<Record>,
}

/// A run of the release workflow, as GitHub reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseRun {
    /// Its number.
    pub id: u64,
    /// The branch it ran on.
    pub branch: String,
    /// The event that started it, such as `workflow_dispatch`.
    pub event: String,
    /// The account that started it.
    pub actor: String,
    /// Its name, which the workflow's `run-name` writes from the inputs.
    pub name: String,
    /// When it started.
    pub created: Timestamp,
    /// When it last changed.
    pub updated: Timestamp,
    /// Whether it has finished.
    pub completed: bool,
}

/// The inputs of a dispatch of the release workflow: a request for, or an
/// approval of, `project` at `commit` in `environment`, with the partners that
/// move with it and any gate waivers from `--override`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseInputs {
    /// A request or an approval.
    pub action: Action,
    /// The project.
    pub project: ProjectName,
    /// The partners that move with it.
    pub with: Vec<ProjectName>,
    /// The environment.
    pub environment: EnvironmentName,
    /// The commit to release.
    pub commit: Commit,
    /// The gates the release waives.
    #[serde(rename = "override")]
    pub overrides: Vec<Gate>,
    /// Why, when it waives any.
    pub reason: Option<String>,
}

impl ReleaseInputs {
    /// The inputs as a dispatch of the release workflow carries them. The
    /// waiver is sent only when there is one, because GitHub refuses an input
    /// the workflow does not declare.
    #[must_use]
    pub fn to_dispatch(&self) -> DispatchInputs {
        let waives = !self.overrides.is_empty();
        let gates: Vec<String> = self.overrides.iter().map(ToString::to_string).collect();
        let partners: Vec<String> = self.with.iter().map(ToString::to_string).collect();
        DispatchInputs {
            action: Some(self.action.to_string()),
            project: Some(self.project.to_string()),
            with: (!partners.is_empty()).then(|| partners.join(",")),
            environment: Some(self.environment.to_string()),
            commit: Some(self.commit.to_string()),
            overrides: waives.then(|| gates.join(",")),
            reason: waives.then(|| self.reason.clone().unwrap_or_default()),
        }
    }
}

/// The inputs of a release workflow dispatch as GitHub carries them, both in
/// the dispatch payload and in the `workflow_dispatch` event's `inputs`: every
/// field is a string, waived gates are comma-separated, and unset inputs are
/// empty strings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchInputs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    with: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    environment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(rename = "override", default, skip_serializing_if = "Option::is_none")]
    overrides: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl DispatchInputs {
    /// `action`, unless it is missing or blank.
    #[must_use]
    pub(crate) fn action(&self) -> Option<&str> {
        given(self.action.as_deref())
    }

    /// The projects of `with`, none when it is missing or blank.
    ///
    /// # Errors
    ///
    /// When a word between the commas is not a project name.
    pub(crate) fn with(&self) -> Result<Vec<ProjectName>, NameError> {
        given(self.with.as_deref())
            .into_iter()
            .flat_map(|projects| projects.split(','))
            .map(str::trim)
            .filter(|project| !project.is_empty())
            .map(str::parse)
            .collect()
    }

    /// `project`, unless it is missing or blank.
    #[must_use]
    pub(crate) fn project(&self) -> Option<&str> {
        given(self.project.as_deref())
    }

    /// `environment`, unless it is missing or blank.
    #[must_use]
    pub(crate) fn environment(&self) -> Option<&str> {
        given(self.environment.as_deref())
    }

    /// `commit`, unless it is missing or blank.
    #[must_use]
    pub(crate) fn commit(&self) -> Option<&str> {
        given(self.commit.as_deref())
    }

    /// `reason`, unless it is missing or blank.
    #[must_use]
    pub(crate) fn reason(&self) -> Option<&str> {
        given(self.reason.as_deref())
    }

    /// The gates of `override`, none when it is missing or blank.
    ///
    /// # Errors
    ///
    /// When a word between the commas is not a gate.
    pub(crate) fn overrides(&self) -> Result<Vec<Gate>, NameError> {
        given(self.overrides.as_deref())
            .into_iter()
            .flat_map(|gates| gates.split(','))
            .map(str::trim)
            .filter(|gate| !gate.is_empty())
            .map(str::parse)
            .collect()
    }
}

/// `input`, unless it is missing or blank.
fn given(input: Option<&str>) -> Option<&str> {
    input.filter(|text| !text.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deployment_state_reads_as_the_specification_names_it() {
        assert_eq!(DeploymentState::InProgress.to_string(), "in progress");
        assert_eq!(
            serde_json::to_string(&DeploymentState::InProgress).unwrap(),
            r#""in_progress""#
        );
    }

    fn inputs(overrides: Vec<Gate>, reason: Option<&str>) -> ReleaseInputs {
        ReleaseInputs {
            action: Action::Request,
            project: "hub/api".parse().unwrap(),
            with: Vec::new(),
            environment: "prod".parse().unwrap(),
            commit: "c0ffee01".parse().unwrap(),
            overrides,
            reason: reason.map(str::to_owned),
        }
    }

    #[test]
    fn dispatch_inputs_read_back_what_a_dispatch_sends() {
        let waiving = inputs(vec![Gate::Window, Gate::Approvals], Some("hotfix"));
        let sent = serde_json::to_value(waiving.to_dispatch()).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "action": "request",
                "project": "hub/api",
                "environment": "prod",
                "commit": "c0ffee01",
                "override": "window,approvals",
                "reason": "hotfix",
            })
        );
        let read: DispatchInputs = serde_json::from_value(sent).unwrap();
        assert_eq!(read.project(), Some("hub/api"));
        assert_eq!(read.environment(), Some("prod"));
        assert_eq!(read.commit(), Some("c0ffee01"));
        assert_eq!(read.overrides().unwrap(), [Gate::Window, Gate::Approvals]);
        assert_eq!(read.reason(), Some("hotfix"));
    }

    #[test]
    fn a_dispatch_without_a_waiver_sends_no_override_and_blank_inputs_are_none() {
        let sent = serde_json::to_value(inputs(Vec::new(), Some("ignored")).to_dispatch()).unwrap();
        assert!(sent.get("override").is_none() && sent.get("reason").is_none());
        let event = serde_json::json!({"project": " ", "override": "", "reason": ""});
        let read: DispatchInputs = serde_json::from_value(event).unwrap();
        assert_eq!(read.project(), None);
        assert_eq!(read.overrides().unwrap(), []);
        assert_eq!(read.reason(), None);
    }
}
