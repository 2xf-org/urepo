//! Reading the core's views into rows and panes.

use std::path::Path;

use urepo_core::run::Scheduler;
use urepo_core::session::Session;
use urepo_core::{Error, release};
use urepo_sys::Sys;

use crate::capabilities::ReleaseCapabilities;
use crate::panes::{ReleasePane, TaskRow};

/// The tasks of the projects of `folder` and everything under them, each with
/// its state from the store, as `urepo task list` reads them.
///
/// # Errors
///
/// When the tasks cannot be listed or a key cannot be computed.
pub(crate) async fn states(
    scheduler: &Scheduler<'_>,
    sys: &dyn Sys,
    folder: &Path,
) -> Result<Vec<TaskRow>, Error> {
    let view = scheduler.task_list(sys, None, folder).await?;
    Ok(view
        .tasks
        .into_iter()
        .map(|status| {
            let confirm = scheduler
                .graph()
                .task(&status.entry.task)
                .is_some_and(|task| task.confirm.is_some());
            TaskRow::new(status, confirm)
        })
        .collect())
}

/// The release status of every project, as `urepo release status` reads it from
/// the workspace root, or the sentence that says why it cannot be read.
pub(crate) async fn release(session: &Session<'_>) -> ReleasePane {
    let capabilities = match ReleaseCapabilities::open(session).await {
        Ok(capabilities) => capabilities,
        Err(error) => return unavailable(&error),
    };
    let graph = match session.graph().await {
        Ok(graph) => graph,
        Err(error) => return unavailable(&error),
    };
    let root = &graph.workspace().folder;
    let projects = match graph.select_projects(None, root) {
        Ok(projects) => projects,
        Err(error) => return unavailable(&error),
    };
    match release::status(session, capabilities.borrow(), &projects).await {
        Ok(status) => ReleasePane::Available { status },
        Err(error) => unavailable(&error),
    }
}

fn unavailable(error: &Error) -> ReleasePane {
    ReleasePane::Unavailable {
        reason: format!("{error:#}"),
    }
}
