//! The `ci` group: commands called by the check and release workflows.

use clap::{Args, Subcommand};
use urepo_old_core::ci::{self, CiJobsView, CiRunView};
use urepo_old_core::release::{self, ReleaseTasks, Scope};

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
    /// Print each runner label and group that has stale work, as a matrix; with GITHUB_OUTPUT set, also write it there.
    Jobs,
    /// Run the stale tasks of one runner label and group; with GITHUB_STEP_SUMMARY set, also write their table there.
    Run {
        /// The runner label, as `urepo ci jobs` prints it.
        runner: String,
        /// The group, as `urepo ci jobs` prints it: the first segment of the project names, and `/<job>` for a task that sets `job`.
        group: String,
    },
    /// Apply one release, or with --list print the releases to apply and summarize the held ones.
    Apply {
        /// The release, `project@environment`, such as `hub/api@prod`.
        #[arg(required_unless_present = "list")]
        release: Option<String>,
        /// Print the releases whose gates pass as a matrix; with GITHUB_OUTPUT set, also write it there.
        #[arg(long, conflicts_with = "release")]
        list: bool,
        /// With --list, the request that started the job, `project@environment` or `all@environment`; exit 3 when it releases nothing for a project.
        #[arg(long, value_name = "REQUEST", requires = "list")]
        request: Option<String>,
        #[command(flatten)]
        dry_run: DryRunFlag,
        #[command(flatten)]
        yes: YesFlag,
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
        Action::Run { runner, group } => {
            let progress = Progress::new(context.sys());
            let ran = ci::run(session, &runner, &group, &progress).await;
            progress.finish();
            let view = ran?;
            progress::warn(&view.run.remote_problems);
            context.report(&view)
        }
        Action::Apply {
            release,
            list,
            request,
            dry_run,
            yes,
        } => match (release, list) {
            (_, true) => {
                let capabilities = ReleaseCapabilities::open(session).await?;
                let requested = match request {
                    Some(text) => Some(Scope::resolve(context.graph().await?, &text)?),
                    None => None,
                };
                let view =
                    release::ci_apply_list(session, capabilities.borrow(), requested.as_ref())
                        .await?;
                context.report(&view)
            }
            (Some(target), false) => {
                let scheduler = context.scheduler().await?;
                let address = scheduler.graph().release_address(&target)?;
                let capabilities = ReleaseCapabilities::open(session).await?;
                let progress = Progress::new(context.sys());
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
    }
}

impl View for CiJobsView {
    fn text(&self) -> String {
        if self.jobs.is_empty() {
            return "no job has stale work".to_owned();
        }
        let mut table = Table::new(["runner", "group", "stale tasks"]);
        for job in &self.jobs {
            table.push([
                job.runner.clone(),
                job.group.clone(),
                names::list(&job.stale),
            ]);
        }
        table.render()
    }
}

impl View for CiRunView {
    fn text(&self) -> String {
        format!(
            "runner  {}\ngroup   {}\n\n{}",
            self.runner,
            self.group,
            self.run.text()
        )
    }
}
