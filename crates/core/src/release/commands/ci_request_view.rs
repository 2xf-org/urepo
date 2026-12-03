//! `urepo ci request`: in the release workflow's `request` job, a dispatch's request or approval
//! written as one release record for each project it names, once the run vouches for them.

use serde::{Deserialize, Serialize};
use urepo_sys::Sys;

use crate::actions;
use crate::error::{Error, Exits};
use crate::model::{DryRun, ProjectName, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::capabilities::github::{DeploymentId, DispatchInputs, ReleaseInputs};
use crate::release::commands::release_plan_view::{self, ReleasePlanView};
use crate::release::commands::release_request_view;
use crate::release::gates::main_settings::MainSettings;
use crate::release::release_error::ReleaseError;
use crate::release::requests::read;
use crate::release::requests::record::{Action, Record};
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// A dispatch of the release workflow, as `urepo ci request` reads it from the
/// `workflow_dispatch` event at `GITHUB_EVENT_PATH` and from `GITHUB_RUN_ID`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseRequest {
    /// The action, the projects, the environment, the commit and the waiver.
    pub inputs: ReleaseInputs,
    /// The account that dispatched the run.
    pub actor: String,
    /// The run.
    pub run: u64,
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
    /// Reads the dispatch from the `workflow_dispatch` event at
    /// `GITHUB_EVENT_PATH` and the run from `GITHUB_RUN_ID`.
    ///
    /// # Errors
    ///
    /// When the event or the run is missing, the event is not JSON, or an
    /// input is missing or holds an invalid name, commit or gate.
    pub fn from_event(sys: &dyn Sys) -> Result<Self, Error> {
        let setup = |reason: String| ReleaseError::Setup { reason };
        let Some((path, bytes)) = actions::event_bytes(sys)? else {
            return Err(setup(
                "no event: `urepo ci request` runs in the release workflow, dispatched with \
                 `urepo release request` or `urepo release approve`"
                    .to_owned(),
            )
            .into());
        };
        let event: DispatchEvent = serde_json::from_slice(&bytes).map_err(|error| {
            setup(format!(
                "the event at {} is not JSON: {error}",
                path.display()
            ))
        })?;
        let run = actions::run_identity(sys)
            .map_err(|missing| setup(format!("{} is not a number", missing.name)))?
            .ok_or_else(|| setup(format!("{} is not set", actions::RUN_ID)))?
            .run;
        let actor = event
            .sender
            .map(|sender| sender.login)
            .ok_or_else(|| setup("the event names no sender".to_owned()))?;
        let inputs = &event.inputs;
        let invalid = |error: crate::model::NameError| setup(error.to_string());
        Ok(Self {
            inputs: ReleaseInputs {
                action: parse_input(inputs.action(), "action")?,
                project: parse_input(inputs.project(), "project")?,
                with: inputs.with().map_err(invalid)?,
                environment: parse_input(inputs.environment(), "environment")?,
                commit: parse_input(inputs.commit(), "commit")?,
                overrides: inputs.overrides().map_err(invalid)?,
                reason: inputs.reason().map(str::to_owned),
            },
            actor,
            run,
        })
    }
}

/// Parses one input of the event as a `T`, or explains which input is
/// missing.
fn parse_input<T>(text: Option<&str>, input: &str) -> Result<T, ReleaseError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    let text = text.ok_or_else(|| ReleaseError::Setup {
        reason: format!("the dispatch has no `{input}` input"),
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
    /// Whether the records were written.
    pub dry_run: DryRun,
    /// One record for each project the dispatch names, the lead first.
    pub records: Vec<Record>,
    /// The deployment of each record, unless this was a dry run.
    pub written: Vec<DeploymentId>,
    /// For a request, what releasing the lead would do now.
    pub plan: Option<ReleasePlanView>,
}

/// Writes the release records of `request`, one for each project it names,
/// after checking that its run vouches for them: for a request, that the
/// commit is on the main branch, every gate it waives may be waived, and it
/// names each partner a contract moves with it; for an approval, that the
/// account approves releases of each project there and approves the newest
/// request.
///
/// # Errors
///
/// When a project does not release to the environment, a check above fails,
/// or GitHub does not answer.
pub async fn ci_request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    request: &ReleaseRequest,
    dry_run: DryRun,
) -> Result<CiRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let capabilities = Reach::of(capabilities, session, graph)?;
    let inputs = &request.inputs;
    let members: Vec<&ProjectName> = std::iter::once(&inputs.project)
        .chain(&inputs.with)
        .collect();
    let mut subjects = Vec::with_capacity(members.len());
    for member in &members {
        subjects.push(Subject::new(
            graph,
            &ReleaseAddress {
                project: (*member).clone(),
                environment: inputs.environment.clone(),
            },
        )?);
    }
    let main_branch = subject::main_branch(graph)?;
    let lead = ReleaseAddress {
        project: inputs.project.clone(),
        environment: inputs.environment.clone(),
    };
    let mut plan = None;
    let mut approved = Vec::with_capacity(subjects.len());
    match inputs.action {
        Action::Request => {
            release_request_view::check_waiver(&inputs.overrides, inputs.reason.as_deref())?;
            release_request_view::check_on_main(sys, graph, capabilities, &inputs.commit).await?;
            let planned = release_plan_view::plan(
                session,
                capabilities.capabilities(),
                None,
                &lead,
                Some(&inputs.commit),
                None,
            )
            .await?;
            check_partners(&planned, &inputs.with)?;
            plan = Some(planned);
            approved.resize(subjects.len(), None);
        }
        Action::Approve => {
            for subject in &subjects {
                approved.push(Some(
                    check_approval(sys, capabilities, subject, request, main_branch).await?,
                ));
            }
        }
    }
    let records: Vec<Record> = members
        .iter()
        .zip(approved)
        .map(|(member, approves)| Record {
            action: inputs.action,
            project: inputs.project.clone(),
            with: inputs.with.clone(),
            member: (*member).clone(),
            environment: inputs.environment.clone(),
            commit: inputs.commit.clone(),
            overrides: inputs.overrides.clone(),
            reason: inputs.reason.clone(),
            actor: request.actor.clone(),
            run: request.run,
            request: approves,
        })
        .collect();
    let mut written = Vec::new();
    if dry_run == DryRun::Off {
        check_run(sys, capabilities, &records[0], main_branch).await?;
        for (subject, record) in subjects.iter().zip(&records) {
            written.push(
                capabilities
                    .github
                    .create_release_record(sys, &subject.record_name(None), record)
                    .await?,
            );
        }
    }
    Ok(CiRequestView {
        v: 1,
        dry_run,
        records,
        written,
        plan,
    })
}

/// Refuses a request that changes a contract without naming each partner
/// that must move with it and has no request that does.
fn check_partners(plan: &ReleasePlanView, with: &[ProjectName]) -> Result<(), ReleaseError> {
    let Some(joint) = &plan.joint else {
        return Ok(());
    };
    let missing: Vec<String> = joint
        .partners
        .iter()
        .filter(|partner| !partner.ready && !with.contains(&partner.project))
        .map(|partner| format!("`{}` (contract `{}`)", partner.project, partner.contract))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = joint
        .partners
        .iter()
        .filter(|partner| !partner.ready)
        .map(|partner| partner.project.as_str())
        .collect();
    Err(ReleaseError::Refused {
        reason: format!(
            "{} at {} changes a contract, so {} must move with it: request them together with \
             --with {}",
            plan.project,
            plan.target,
            missing.join(", "),
            names.join(",")
        ),
    })
}

/// The run of the request the approval approves: the newest request of
/// `subject`, whose commit must be the one the approval names, approved by
/// an account its `approvers` on the main branch name.
async fn check_approval(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    request: &ReleaseRequest,
    main_branch: &str,
) -> Result<u64, Error> {
    let address = subject.address();
    let refused = |reason: String| -> Error { ReleaseError::Refused { reason }.into() };
    let main = capabilities.github.branch_head(sys, main_branch).await?;
    let settings = MainSettings::read(sys, capabilities, subject, &main).await?;
    let Some(settings) = settings.filter(|settings| settings.approvals > 0) else {
        return Err(refused(format!("{address} needs no approvals")));
    };
    let mut named = false;
    for approver in &settings.approvers {
        named = if approver.contains('/') {
            capabilities
                .github
                .team_member(sys, approver, &request.actor)
                .await?
        } else {
            approver.eq_ignore_ascii_case(&request.actor)
        };
        if named {
            break;
        }
    }
    if !named {
        return Err(refused(format!(
            "{} is not among the approvers of {address}",
            request.actor
        )));
    }
    let newest = read::newest(sys, capabilities.github, subject, main_branch).await?;
    let Some(newest) = newest else {
        return Err(refused(format!("{address} has no request to approve")));
    };
    if newest.record.commit != request.inputs.commit {
        return Err(refused(format!(
            "the newest request for {address} is for {}, not {}",
            newest.record.commit, request.inputs.commit
        )));
    }
    Ok(newest.record.run)
}

/// Refuses to write records that their run would not vouch for: the run's
/// name must ask for exactly what the records say, on the main branch, from
/// the account that dispatched it.
async fn check_run(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    record: &Record,
    main_branch: &str,
) -> Result<(), Error> {
    let run = capabilities
        .github
        .release_run(sys, record.run)
        .await?
        .ok_or_else(|| ReleaseError::Refused {
            reason: format!("run {} is not a run of the release workflow", record.run),
        })?;
    if run.branch != main_branch {
        return Err(ReleaseError::Refused {
            reason: format!(
                "the release workflow ran on `{}`: dispatch it on `{main_branch}`",
                run.branch
            ),
        }
        .into());
    }
    if !run.actor.eq_ignore_ascii_case(&record.actor) || !record.named_by(&run.name) {
        return Err(ReleaseError::Refused {
            reason: format!(
                "the run is named `{}`, which does not ask for `{}`: the workflow's `run-name` \
                 must write the inputs as `urepo config init` does",
                run.name,
                record.run_name()
            ),
        }
        .into());
    }
    Ok(())
}

impl Exits for CiRequestView {}
