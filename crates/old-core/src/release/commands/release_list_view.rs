//! `urepo release list <project@env>`: past releases, from the deployments.

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::model::{EnvironmentName, ProjectName, ReleaseAddress};
use crate::release::capabilities::forge::{Forge, PastRelease};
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
    /// Every deployment that recorded an attempt to release, newest first.
    pub releases: Vec<PastRelease>,
}

/// The past releases of `address`, read from the deployments.
///
/// # Errors
///
/// When the address names no release, or the forge fails to answer.
pub async fn list(
    session: &Session<'_>,
    forge: &dyn Forge,
    address: &ReleaseAddress,
) -> Result<ReleaseListView, Error> {
    let graph = session.graph().await?;
    Subject::new(graph, address)?;
    let releases = forge
        .releases(session.sys(), &address.environment, &address.project, None)
        .await?;
    Ok(ReleaseListView {
        v: 1,
        project: address.project.clone(),
        environment: address.environment.clone(),
        releases,
    })
}

impl Exits for ReleaseListView {}
