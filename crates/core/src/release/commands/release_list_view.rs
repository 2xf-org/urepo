//! `urepo release list <project@env>`: past releases, from the deployment
//! records.

use serde::Serialize;
use urepo_sys::Timestamp;

use crate::error::{Error, Exits};
use crate::model::{Commit, EnvironmentName, InstanceName, ProjectName, ReleaseAddress};
use crate::release::capabilities::github::{DeploymentId, DeploymentState, GitHub};
use crate::release::reconciler::rollout::Rollout;
use crate::release::subject::Subject;
use crate::session::Session;

/// The view of `urepo release list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseListView {
    /// The version of the view.
    pub v: u32,
    /// The project.
    pub project: ProjectName,
    /// The environment.
    pub environment: EnvironmentName,
    /// Every deployment record of every instance, newest first.
    pub releases: Vec<PastRelease>,
}

/// One deployment record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PastRelease {
    /// The record's identifier.
    pub id: DeploymentId,
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// The commit released.
    pub commit: Commit,
    /// The record's latest state.
    pub state: DeploymentState,
    /// When that state was set, in RFC 3339.
    pub updated: Timestamp,
}

/// The past releases of `address`, read from GitHub's deployment records.
/// `registry` answers the instances of a release table whose extension lists
/// them; `instance` limits the list to one instance.
///
/// # Errors
///
/// When the address names no release, the instance is unknown, or GitHub
/// fails to answer.
pub async fn list(
    session: &Session<'_>,
    github: &dyn GitHub,
    address: &ReleaseAddress,
    instance: Option<&InstanceName>,
) -> Result<ReleaseListView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let registry = session.registry()?;
    let subject = Subject::new(graph, address)?;
    let rollout = Rollout::of(sys, graph, registry, &subject).await?;
    let mut releases = Vec::new();
    for position in rollout.select(address, instance)? {
        let instance = &rollout.instances[position];
        let name = subject.record_name(instance.as_ref());
        let records = github.deployment_records(sys, &name).await?;
        releases.extend(records.into_iter().map(|record| PastRelease {
            id: record.id,
            instance: instance.clone(),
            commit: record.commit,
            state: record.state,
            updated: record.updated,
        }));
    }
    releases.sort_by(|left, right| right.id.cmp(&left.id));
    Ok(ReleaseListView {
        v: 1,
        project: address.project.clone(),
        environment: address.environment.clone(),
        releases,
    })
}

impl Exits for ReleaseListView {}
