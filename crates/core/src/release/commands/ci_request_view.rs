//! `urepo ci request`: in the release workflow, the release file written on a new branch and the
//! pull request opened with the plan as its body.

use serde::{Deserialize, Serialize};
use urepo_sys::Sys;

use crate::actions;
use crate::config::ReleaseFile;
use crate::error::{Error, Exits};
use crate::model::{Commit, DryRun, EnvironmentName, Gate, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::github::{DispatchInputs, FileChange, ReleaseInputs};
use crate::release::capabilities::task_runner::TaskRunner;
use crate::release::commands::release_plan_view::{self, ReleasePlanView};
use crate::release::commands::release_request_view;
use crate::release::release_error::ReleaseError;
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// Explicit overrides passed to `urepo ci request`, each winning over the
/// `workflow_dispatch` event at `GITHUB_EVENT_PATH`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestOverrides {
    /// The project to release; the event's `project` input by default.
    pub project: Option<ProjectName>,
    /// The environment to release it to; the event's `environment` input by default.
    pub environment: Option<EnvironmentName>,
    /// The commit to release; the event's `commit` input by default.
    pub commit: Option<Commit>,
    /// Gates to waive; the event's `override` input by default.
    pub overrides: Vec<Gate>,
    /// Why the gates are waived; the event's `reason` input by default.
    pub reason: Option<String>,
    /// The account that asked; the event's `sender.login` by default.
    pub requested_by: Option<String>,
}

/// A release asked of the release workflow, as `urepo ci request` reads it from
/// the workflow's inputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseRequest {
    /// The project, environment, commit and waiver.
    pub inputs: ReleaseInputs,
    /// The account that asked, which the release file records.
    pub requested_by: Option<String>,
}

/// The part of a `workflow_dispatch` event that `urepo ci request` reads.
#[derive(Debug, Default, Deserialize)]
struct DispatchEvent {
    #[serde(default)]
    inputs: DispatchInputs,
    sender: Option<Sender>,
}

/// The account that triggered the event.
#[derive(Debug, Deserialize)]
struct Sender {
    login: String,
}

impl ReleaseRequest {
    /// Builds a release request from `overrides` and the `workflow_dispatch`
    /// event at `GITHUB_EVENT_PATH`, with explicit overrides winning over the
    /// event.
    ///
    /// # Errors
    ///
    /// When the event file cannot be read, is not valid JSON, omits a required
    /// input that no override supplies, or holds an invalid name or gate.
    pub fn from_event(sys: &dyn Sys, overrides: RequestOverrides) -> Result<Self, Error> {
        let event = read_event(sys)?;
        let inputs = &event.inputs;
        let project = match overrides.project {
            Some(project) => project,
            None => parse_input(inputs.project(), "project")?,
        };
        let environment = match overrides.environment {
            Some(environment) => environment,
            None => parse_input(inputs.environment(), "environment")?,
        };
        let commit = match overrides.commit {
            Some(commit) => commit,
            None => parse_input(inputs.commit(), "commit")?,
        };
        let gates = if overrides.overrides.is_empty() {
            inputs.overrides().map_err(|error| ReleaseError::Setup {
                reason: error.to_string(),
            })?
        } else {
            overrides.overrides
        };
        Ok(Self {
            inputs: ReleaseInputs {
                project,
                environment,
                commit,
                overrides: gates,
                reason: overrides
                    .reason
                    .or_else(|| inputs.reason().map(str::to_owned)),
            },
            requested_by: overrides
                .requested_by
                .or_else(|| event.sender.map(|sender| sender.login)),
        })
    }
}

/// Reads the `workflow_dispatch` event from `GITHUB_EVENT_PATH`, or an empty
/// event when the variable is unset so overrides alone can supply everything.
fn read_event(sys: &dyn Sys) -> Result<DispatchEvent, Error> {
    let Some((path, bytes)) = actions::event_bytes(sys)? else {
        return Ok(DispatchEvent::default());
    };
    serde_json::from_slice(&bytes).map_err(|error| {
        ReleaseError::Setup {
            reason: format!("the event at {} is not JSON: {error}", path.display()),
        }
        .into()
    })
}

/// Parses one input of the event as a `T`, or explains which flag or input is
/// missing.
fn parse_input<T>(text: Option<&str>, input: &str) -> Result<T, ReleaseError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    let text = text.ok_or_else(|| ReleaseError::Setup {
        reason: format!(
            "no {input}: pass --{input}, or run it from a workflow_dispatch event whose inputs name one"
        ),
    })?;
    text.parse().map_err(|error: T::Err| ReleaseError::Setup {
        reason: error.to_string(),
    })
}

/// The view of `urepo ci request`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CiRequestView {
    /// The version of the view.
    pub v: u32,
    /// Whether the branch and the pull request were created.
    pub dry_run: DryRun,
    /// The branch and the file on it, and the pull request's title and body.
    pub change: FileChange,
    /// The number of the pull request, unless this was a dry run.
    pub pull_request: Option<u64>,
    /// The plan the body shows.
    pub plan: ReleasePlanView,
}

/// Writes the release file of `request` on a new branch and opens the pull
/// request whose body is the plan. The workflow runs it as the urepo app,
/// so the person who asked can approve the pull request.
///
/// # Errors
///
/// As [`request`](crate::release::commands::release_request_view::request), and when the branch or the pull request cannot be
/// created.
pub async fn ci_request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    tasks: &dyn TaskRunner,
    request: &ReleaseRequest,
    dry_run: DryRun,
) -> Result<CiRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::of(capabilities, session, graph)?;
    let inputs = &request.inputs;
    let address = ReleaseAddress {
        project: inputs.project.clone(),
        environment: inputs.environment.clone(),
    };
    let subject = Subject::new(graph, &address)?;
    release_request_view::check_waiver(&inputs.overrides, inputs.reason.as_deref())?;
    release_request_view::check_on_main(sys, graph, capabilities, &inputs.commit).await?;
    let plan = release_plan_view::plan(
        session,
        capabilities.capabilities(),
        tasks,
        &address,
        Some(&inputs.commit),
        None,
    )
    .await?;
    let file = ReleaseFile {
        environment: inputs.environment.clone(),
        project: inputs.project.clone(),
        commit: inputs.commit.clone(),
        requested_by: request.requested_by.clone(),
        overrides: (!inputs.overrides.is_empty()).then(|| inputs.overrides.clone()),
        reason: inputs.reason.clone(),
    };
    let change = FileChange {
        branch: format!(
            "urepo/release/{}/{}/{}",
            inputs.environment, inputs.project, inputs.commit
        ),
        base: subject::main_branch(graph)?.to_owned(),
        path: subject.file_path(),
        content: file.to_toml(),
        title: format!("Release {address} at {}", inputs.commit),
        body: plan.markdown(),
    };
    let pull_request = match dry_run {
        DryRun::Off => Some(capabilities.github.open_pull_request(sys, &change).await?),
        DryRun::On => None,
    };
    Ok(CiRequestView {
        v: 1,
        dry_run,
        change,
        pull_request,
        plan,
    })
}

impl Exits for CiRequestView {}
