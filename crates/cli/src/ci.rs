//! The `ci` group: commands called by the check and release workflows.

use clap::{Args, Subcommand};
use urepo_core::ci::{self, CiJobsView, CiRunView};
use urepo_core::release::{self, ReleaseRequest, ReleaseTasks};

use crate::capabilities::ReleaseCapabilities;
use crate::context::Context;
use crate::names;
use crate::progress::{self, Progress};
use crate::table::Table;
use crate::view::{Report, View};

/// The arguments of `urepo ci`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The commands of the `ci` group.
#[derive(Debug, Subcommand)]
#[expect(
    clippy::doc_markdown,
    reason = "clap prints these comments as help text, which names variables as they are spelled"
)]
enum Action {
    /// Print the runner labels that have stale work, as a matrix; with GITHUB_OUTPUT set, also write it there.
    Jobs,
    /// Run the stale tasks of one runner label; with GITHUB_STEP_SUMMARY set, also write their table there.
    Run {
        /// The runner label, as `urepo ci jobs` prints it.
        runner: String,
    },
    /// In the release workflow, record the request or approval of the workflow_dispatch event at GITHUB_EVENT_PATH.
    Request,
    /// Run the reconciler for one pending release, or with --list print the pending ones.
    Apply {
        /// The release, `project@environment`, such as `hub/api@prod`.
        #[arg(required_unless_present = "list")]
        release: Option<String>,
        /// Print the pending releases as a matrix; with GITHUB_OUTPUT set, also write it there.
        #[arg(long, conflicts_with = "release")]
        list: bool,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let session = context.session();
    match arguments.action {
        Action::Jobs => {
            let view = ci::jobs(session).await?;
            context.report(&view)
        }
        Action::Run { runner } => {
            let progress = Progress::new(context);
            let ran = ci::run(session, &runner, &progress).await;
            progress.finish();
            let view = ran?;
            progress::warn(&view.run.remote_problems);
            context.report(&view)
        }
        Action::Request => {
            let request = ReleaseRequest::from_event(context.sys())?;
            let capabilities = ReleaseCapabilities::open(session).await?;
            let view =
                release::ci_request(session, capabilities.borrow(), &request, context.dry_run())
                    .await;
            context.report(&view?)
        }
        Action::Apply { release, list } => match (release, list) {
            (_, true) => {
                let capabilities = ReleaseCapabilities::open(session).await?;
                let view = release::ci_apply_list(session, capabilities.borrow()).await?;
                context.report(&view)
            }
            (Some(target), false) => {
                let scheduler = context.scheduler().await?;
                let address = scheduler.graph().release_address(&target)?;
                let capabilities = ReleaseCapabilities::open(session).await?;
                let progress = Progress::new(context);
                let tasks = ReleaseTasks {
                    scheduler,
                    catalog: session.catalog(),
                    outside: session.outside(),
                    observer: &progress,
                    confirmation: context.confirmation(),
                };
                let applied = release::ci_apply(
                    session,
                    capabilities.borrow(),
                    &tasks,
                    &address,
                    context.dry_run(),
                )
                .await;
                progress.finish();
                context.report(&applied?)
            }
            (None, false) => unreachable!("clap requires a release unless --list is given"),
        },
    }
}

impl View for CiJobsView {
    fn text(&self) -> String {
        if self.jobs.is_empty() {
            return "no job has stale work".to_owned();
        }
        let mut table = Table::new(["runner", "stale tasks"]);
        for job in &self.jobs {
            table.push([job.runner.clone(), names::list(&job.stale)]);
        }
        table.render()
    }
}

impl View for CiRunView {
    fn text(&self) -> String {
        format!("runner  {}\n\n{}", self.runner, self.run.text())
    }
}
