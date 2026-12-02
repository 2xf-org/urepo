//! `urepo ui`: serving the document while it is kept fresh.

use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use futures::future;
use serde::Serialize;
use urepo_core::Exits;
use urepo_core::run::Scheduler;
use urepo_core::session::Session;
use urepo_sys::Sys;

use crate::context::Context;
use crate::exit::Exit;
use crate::panes::{self, Document, Recorder};
use crate::ui::{self, Arguments};
use crate::view::{Report, View};

/// How often the states of the tasks are read again.
const STATES_EVERY: Duration = Duration::from_secs(2);

/// How often the release status is read again, which asks GitHub.
const RELEASE_EVERY: Duration = Duration::from_secs(60);

/// What `urepo ui` prints once it listens.
#[derive(Debug, Serialize)]
struct Listening {
    v: u32,
    url: String,
    port: u16,
}

impl Exits for Listening {}

impl View for Listening {
    fn text(&self) -> String {
        format!(
            "serving {} to this machine only, read only; stop it with control-C",
            self.url
        )
    }
}

/// Serves the document of the tasks under the folder, and of every
/// project's releases, until the process is stopped.
///
/// # Errors
///
/// When the tasks cannot be listed or the port cannot be bound.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let scheduler = context.scheduler().await?;
    let sys = context.sys();
    let rows = panes::states(&scheduler, sys, context.folder()).await?;
    // The handler outlives this call's borrows, so it holds the document
    // through a shared pointer.
    let recorder = Arc::new(Recorder::new(Document::new(rows)));
    let served = Arc::clone(&recorder);
    let serving = sys.serve(
        arguments.port.unwrap_or(0),
        Box::new(move |request| served.with(|document| ui::respond(document, request))),
    )?;
    let listening = Listening {
        v: 1,
        url: format!("http://127.0.0.1:{}/", serving.port),
        port: serving.port,
    };
    let announced = context.report(&listening)?;
    if !announced.silent {
        writeln!(std::io::stdout().lock(), "{}", announced.body)?;
    }
    let refreshing = future::join(
        refresh_states(scheduler, sys, context, &recorder),
        refresh_release(context.session(), &recorder),
    );
    let ended = future::select(serving.until_dropped, Box::pin(refreshing)).await;
    drop(ended);
    Ok(Report {
        body: String::new(),
        exit: Exit::SUCCESS,
        silent: true,
    })
}

/// Reads the states again every [`STATES_EVERY`], for as long as it is polled.
async fn refresh_states(
    scheduler: Scheduler<'_>,
    sys: &dyn Sys,
    context: &Context<'_>,
    recorder: &Recorder,
) {
    loop {
        sys.sleep(STATES_EVERY).await;
        match panes::states(&scheduler, sys, context.folder()).await {
            Ok(rows) => recorder.with(|document| {
                document.reload(rows);
                document.problem = None;
            }),
            Err(error) => {
                recorder.with(|document| document.problem = Some(format!("{error:#}")));
            }
        }
    }
}

/// Reads the release status now and again every [`RELEASE_EVERY`], for as
/// long as it is polled.
async fn refresh_release(session: &Session<'_>, recorder: &Recorder) {
    loop {
        let pane = panes::release(session).await;
        recorder.with(|document| document.set_release(pane));
        session.sys().sleep(RELEASE_EVERY).await;
    }
}
