//! The `release` group: the releases of a project in each environment.

use clap::{Args, Subcommand};
use urepo_core::model::{Commit, Gate, InstanceName, ProjectName};
use urepo_core::release::{self, ReleaseTasks, Waiver};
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
    /// Print per project and environment the live commit, the desired commit and the gate that holds it.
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
        /// Plan only this instance.
        #[arg(long)]
        instance: Option<InstanceName>,
        #[command(flatten)]
        yes: YesFlag,
    },
    /// Ask the release workflow to record a request; `--with` names partners, `--override` and `--reason` waive a gate.
    Request {
        /// The release, `project@environment`, such as `hub/api@prod`.
        target: String,
        /// A partner to release at the same commit, such as one a contract binds. Repeat it for each.
        #[arg(long = "with", value_name = "PROJECT")]
        with: Vec<ProjectName>,
        /// The commit to release; by default the commit live in the preceding environment.
        #[arg(long)]
        commit: Option<Commit>,
        /// A gate to waive: after, window or contract. Repeat it for each gate.
        #[arg(long = "override", value_name = "GATE")]
        overrides: Vec<Gate>,
        /// Why the gates are waived, which a waiver requires.
        #[arg(long)]
        reason: Option<String>,
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Ask the release workflow to record your approval of the newest request.
    Approve {
        /// The release, `project@environment`, such as `hub/api@prod`.
        target: String,
        /// A partner whose newest request, for the same commit, you approve too. Repeat it for each.
        #[arg(long = "with", value_name = "PROJECT")]
        with: Vec<ProjectName>,
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Print past releases from the deployment records.
    List {
        /// The release, `project@environment`, such as `hub/api@prod`.
        target: String,
        /// List the records of this instance only.
        #[arg(long)]
        instance: Option<InstanceName>,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let session = context.session();
    match arguments.action {
        Action::List { target, instance } => {
            let graph = context.graph().await?;
            let address = graph.release_address(&target)?;
            let github = Github::new(&graph.workspace().folder);
            let view = release::list(session, &github, &address, instance.as_ref()).await?;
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
            instance,
            yes,
        } => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let graph = context.graph().await?;
            let address = graph.release_address(&target)?;
            let progress = Progress::new();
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
                Some(&tasks),
                &address,
                commit.as_ref(),
                instance.as_ref(),
            )
            .await;
            progress.finish();
            context.report(&view?)
        }
        Action::Request {
            target,
            with,
            commit,
            overrides,
            reason,
            dry_run,
        } => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let graph = context.graph().await?;
            let address = graph.release_address(&target)?;
            let waiver = Waiver {
                gates: overrides,
                reason,
            };
            let view = release::request(
                session,
                capabilities.borrow(),
                &address,
                &with,
                commit.as_ref(),
                &waiver,
                dry_run.get(),
            )
            .await?;
            context.report(&view)
        }
        Action::Approve {
            target,
            with,
            dry_run,
        } => {
            let capabilities = ReleaseCapabilities::open(session).await?;
            let graph = context.graph().await?;
            let address = graph.release_address(&target)?;
            let view = release::approve(
                session,
                capabilities.borrow(),
                &address,
                &with,
                dry_run.get(),
            )
            .await?;
            context.report(&view)
        }
    }
}
