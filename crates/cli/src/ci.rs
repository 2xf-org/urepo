//! The `ci` group: commands called by the check and release workflows.

use clap::{Args, Subcommand};
use urepo_core::ci::{self, CiJobsView, CiResultView, CiRunView};
use urepo_core::release::{self, ReleaseRequest, ReleaseTasks};
use urepo_core::run::{CanaryVerdict, CiCanaryView};
use urepo_ext::Github;

use crate::capabilities::ReleaseCapabilities;
use crate::context::Context;
use crate::flags::{DryRunFlag, YesFlag};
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
    /// Print the jobs that have stale work, as a matrix; with GITHUB_OUTPUT set, also write it there.
    Jobs,
    /// Run one job: resolve again, then run what is still stale.
    Run {
        /// The job, `<project>+<runner>`, as `urepo ci jobs` prints it.
        job: String,
    },
    /// Summarize all jobs, update the pull request comment, and exit 1 if any task failed.
    Result,
    /// In the release workflow, record the request or approval of the workflow_dispatch event at GITHUB_EVENT_PATH.
    Request {
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Run the reconciler for one pending release, or with --list print the pending ones.
    Apply {
        /// The release, `project@environment`, such as `hub/api@prod`.
        #[arg(required_unless_present = "list")]
        release: Option<String>,
        /// Print the pending releases as a matrix; with GITHUB_OUTPUT set, also write it there.
        #[arg(long, conflicts_with = "release")]
        list: bool,
        #[command(flatten)]
        dry_run: DryRunFlag,
        #[command(flatten)]
        yes: YesFlag,
    },
    /// Run the canary: every task again, ignoring the store, compared with its record.
    Canary {
        #[command(flatten)]
        yes: YesFlag,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let session = context.session();
    match arguments.action {
        Action::Jobs => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let view = ci::jobs(session, capabilities.borrow()).await?;
            context.report(&view)
        }
        Action::Run { job } => {
            let progress = Progress::new();
            let ran = ci::run(session, &job, &progress).await;
            progress.finish();
            let view = ran?;
            progress::warn(&view.run.remote_problems);
            context.report(&view)
        }
        Action::Result => {
            let github = Github::new(&context.graph().await?.workspace().folder);
            let view = ci::result(session, &github).await?;
            context.report(&view)
        }
        Action::Request { dry_run } => {
            let request = ReleaseRequest::from_event(context.sys())?;
            let capabilities = ReleaseCapabilities::open(session).await?;
            let view =
                release::ci_request(session, capabilities.borrow(), &request, dry_run.get()).await;
            context.report(&view?)
        }
        Action::Apply {
            release,
            list,
            dry_run,
            yes,
        } => match (release, list) {
            (_, true) => {
                let capabilities = ReleaseCapabilities::open(session).await?;
                let view = release::ci_apply_list(session, capabilities.borrow()).await?;
                context.report(&view)
            }
            (Some(target), false) => {
                let scheduler = context.scheduler().await?;
                let address = scheduler.graph().release_address(&target)?;
                let capabilities = ReleaseCapabilities::open(session).await?;
                let progress = Progress::new();
                let tasks = ReleaseTasks {
                    scheduler,
                    catalog: session.catalog(),
                    outside: session.outside(),
                    observer: &progress,
                    confirmation: yes.confirmation(),
                };
                let applied = release::ci_apply(
                    session,
                    capabilities.borrow(),
                    &tasks,
                    &address,
                    dry_run.get(),
                )
                .await;
                progress.finish();
                context.report(&applied?)
            }
            (None, false) => unreachable!("clap requires a release unless --list is given"),
        },
        Action::Canary { yes } => {
            let scheduler = context.scheduler().await?;
            let progress = Progress::new();
            let ran = scheduler
                .ci_canary(context.sys(), yes.confirmation(), &progress)
                .await;
            progress.finish();
            let view = ran?;
            progress::warn(&view.remote_problems);
            context.report(&view)
        }
    }
}

impl View for CiJobsView {
    fn text(&self) -> String {
        if self.jobs.is_empty() {
            return "no job has stale work".to_owned();
        }
        let mut table = Table::new(["job", "runner", "stale tasks"]);
        for job in &self.jobs {
            table.push([job.id.clone(), job.runner.clone(), names::list(&job.stale)]);
        }
        table.render()
    }
}

impl View for CiRunView {
    fn text(&self) -> String {
        format!("job  {}\n\n{}", self.id, self.run.text())
    }
}

/// The comment `urepo ci result` keeps on the pull request, in Markdown.
impl View for CiResultView {
    fn text(&self) -> String {
        self.comment.trim_end().to_owned()
    }
}

impl View for CiCanaryView {
    fn text(&self) -> String {
        let mut table = Table::new(["task", "state", "verdict", "note"]);
        for report in &self.tasks {
            let verdict = match report.verdict {
                CanaryVerdict::Agreed => "agreed",
                CanaryVerdict::OutputsDiffer => "outputs differ",
                CanaryVerdict::NowFails => "now fails",
                CanaryVerdict::Unrecorded => "unrecorded",
                CanaryVerdict::Uncompared => "not compared",
            };
            let note = if report.removed {
                "its record was removed"
            } else {
                ""
            };
            table.push([
                report.task.to_string(),
                report.state.to_string(),
                verdict.to_owned(),
                note.to_owned(),
            ]);
        }
        table.render()
    }
}
