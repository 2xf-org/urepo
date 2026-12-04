//! The `release` group: the releases of a project in each environment.

use clap::{Args, Subcommand};
use urepo_core::model::{Commit, Gate};
use urepo_core::release::{self, ReleaseTasks, Scope, Waiver};
use urepo_ext::Github;

use crate::capabilities::ReleaseCapabilities;
use crate::context::Context;
use crate::flags::{DryRunFlag, YesFlag};
use crate::progress::Progress;
use crate::view::Report;

/// The arguments of `urepo release`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The commands of the `release` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// Print per project and environment the live commit, how many commits it is behind, the desired commit and what holds it.
    Status {
        /// A project such as `hub/api`, or `hub` for it and everything below; the project of the current folder by default.
        project: Option<String>,
    },
    /// Print what a release would do and the state of each gate; exit 3 when a gate holds it.
    Plan {
        /// The release, `project@environment`, such as `hub/api@prod`.
        target: String,
        /// The commit to release; by default the commit live in the preceding environment.
        #[arg(long)]
        commit: Option<Commit>,
        #[command(flatten)]
        yes: YesFlag,
    },
    /// Request a release, or with `all@environment` every release of an environment; `--override after` with `--reason` waives the gate after.
    Request {
        /// The release, `project@environment`, such as `hub/api@prod`, or `all@environment`.
        target: String,
        /// The commit to release; by default the commit live in the preceding environment.
        #[arg(long)]
        commit: Option<Commit>,
        /// The gate to waive, `after`.
        #[arg(long = "override", value_name = "GATE", requires = "reason")]
        waive: Option<Gate>,
        /// Why the gate is waived, which a waiver requires.
        #[arg(long, requires = "waive")]
        reason: Option<String>,
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Print past releases from the deployments.
    List {
        /// The release, `project@environment`, such as `hub/api@prod`.
        target: String,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let session = context.session();
    match arguments.action {
        Action::List { target } => {
            let graph = context.graph().await?;
            let address = graph.release_address(&target)?;
            let github = Github::new(&graph.workspace().folder);
            let view = release::list(session, &github, &address).await?;
            context.report(&view)
        }
        Action::Status { project } => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let graph = context.graph().await?;
            let projects = graph.select_projects(project.as_deref(), context.folder())?;
            let view = release::status(session, capabilities.borrow(), &projects).await?;
            context.report(&view)
        }
        Action::Plan {
            target,
            commit,
            yes,
        } => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let graph = context.graph().await?;
            let address = graph.release_address(&target)?;
            let progress = Progress::new(context.sys());
            let tasks = ReleaseTasks {
                scheduler: context.scheduler().await?,
                catalog: session.catalog(),
                outside: session.outside(),
                observer: &progress,
                confirmation: yes.confirmation(),
            };
            let view = release::plan(
                session,
                capabilities.borrow(),
                &tasks,
                &address,
                commit.as_ref(),
            )
            .await;
            progress.finish();
            context.report(&view?)
        }
        Action::Request {
            target,
            commit,
            waive,
            reason,
            dry_run,
        } => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let graph = context.graph().await?;
            let scope = Scope::resolve(graph, &target)?;
            let waiver = waive.map(|gate| Waiver {
                gate,
                reason: reason.unwrap_or_default(),
            });
            let view = release::request(
                session,
                capabilities.borrow(),
                &scope,
                commit.as_ref(),
                waiver,
                dry_run.get(),
            )
            .await?;
            context.report(&view)
        }
    }
}
