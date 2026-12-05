//! `urepo release request`: asking the forge to record a request.

use serde::Serialize;

use crate::error::{Error, Exits};
use crate::model::{DryRun, ReleaseAddress};
use crate::release::capabilities::capabilities::{Capabilities, Reach};
use crate::release::commands::release_plan_view;
use crate::release::reconciler::survey;
use crate::release::request::{Ask, Scope};
use crate::release::subject::{self, Subject};
use crate::session::Session;

/// The view of `urepo release request`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseRequestView {
    /// The version of the view.
    pub v: u32,
    /// Whether the request was made.
    pub dry_run: DryRun,
    /// What was, or would be, asked for.
    pub request: Ask,
    /// The name the forge shows the request under.
    pub name: String,
}

/// Requests the releases of `scope` on the main branch. Each release takes
/// the commit that is its target when the request is made: the commit live
/// in the preceding environment, or, in an environment that follows none,
/// the newest commit of the main branch that changes the project and passes
/// its checks.
///
/// # Errors
///
/// When the scope names no release, the one release it names has no target,
/// or the forge fails to answer.
pub async fn request(
    session: &Session<'_>,
    capabilities: Capabilities<'_>,
    scope: &Scope,
    dry_run: DryRun,
) -> Result<ReleaseRequestView, Error> {
    let sys = session.sys();
    let graph = session.graph().await?;
    let reach = Reach::of(capabilities, session, graph)?;
    let branch = subject::main_branch(graph)?;
    if let Some(project) = &scope.project {
        let address = ReleaseAddress {
            project: project.clone(),
            environment: scope.environment.clone(),
        };
        let subject = Subject::new(graph, &address)?;
        let main = survey::main_head(sys, graph, reach).await?;
        let live = reach
            .forge
            .live_commit(sys, &subject.environment.name, &subject.project.name)
            .await?;
        release_plan_view::default_target(sys, graph, reach, &subject, &main, live.as_ref())
            .await?;
    }
    let ask = Ask {
        scope: scope.clone(),
    };
    let name = reach.forge.request(sys, branch, &ask, dry_run).await?;
    Ok(ReleaseRequestView {
        v: 1,
        dry_run,
        request: ask,
        name,
    })
}

impl Exits for ReleaseRequestView {}
