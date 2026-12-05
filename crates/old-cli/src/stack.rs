//! The `stack` group: the services of a project on this machine, and the
//! shortcut `urepo up`.

use std::io::{self, Write as _};

use clap::{Args, Subcommand};
use urepo_old_core::model::DryRun;
use urepo_old_core::run::Reason;
use urepo_old_core::stack::{
    FollowEnding, StackDownView, StackLogsView, StackObserver, StackStatusView, StackUpView,
    Volumes,
};
use urepo_sys::Chunk;

use crate::context::Context;
use crate::exit::Exit;
use crate::flags::{DryRunFlag, YesFlag};
use crate::table::{self, Table};
use crate::view::{Refused, Report, View};

/// The arguments of `urepo stack`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The arguments of `urepo stack up`, which `urepo up` takes too.
#[derive(Args, Debug)]
pub(crate) struct UpArguments {
    /// A project such as `hub/api`, or `hub` for it and everything below; the project of the current folder by default.
    project: Option<String>,
    #[command(flatten)]
    dry_run: DryRunFlag,
}

/// The arguments of `urepo stack down`.
#[derive(Args, Debug)]
pub(crate) struct DownArguments {
    /// A project such as `hub/api`, or `hub` for it and everything below; every stack of this worktree by default.
    project: Option<String>,
    /// Delete the data of the stacks too, after a confirmation.
    #[arg(long)]
    volumes: bool,
    #[command(flatten)]
    dry_run: DryRunFlag,
    #[command(flatten)]
    yes: YesFlag,
}

/// The commands of the `stack` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// Start the project and the projects it requires, then follow their output.
    Up(UpArguments),
    /// Stop a project's stack and the stacks it requires, or every stack of this worktree.
    Down(DownArguments),
    /// Print the running services, their health and their addresses.
    Status,
    /// Follow the output of a project's stack and the stacks it requires.
    Logs {
        /// The project that owns the stack.
        project: String,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    match arguments.action {
        Action::Up(arguments) => up(arguments, context).await,
        Action::Down(arguments) => down(arguments, context).await,
        Action::Status => {
            let stacks = context.stacks().await?;
            let view = stacks.status().await?;
            context.report(&view)
        }
        Action::Logs { project } => {
            let stacks = context.stacks().await?;
            let observer = Passed::new(context);
            let logged = stacks.logs(&project, &observer).await;
            context.report(&logged?)
        }
    }
}

/// `urepo stack up`: starts the stacks, prints what started, then follows
/// their output until the person stops it.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub(crate) async fn up(arguments: UpArguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let stacks = context.stacks().await?;
    let view = stacks
        .up(
            arguments.project.as_deref(),
            context.folder(),
            arguments.dry_run.get(),
        )
        .await?;
    let report = context.report(&view)?;
    if view.dry_run == DryRun::On || view.failure.is_some() {
        return Ok(report);
    }
    if !report.silent {
        writeln!(io::stdout().lock(), "{}", report.body)?;
    }
    let observer = Passed::new(context);
    let ending = stacks.follow(&view.projects, &observer).await?;
    let failed = matches!(ending, FollowEnding::Failed { .. });
    Ok(Report {
        body: ended(&ending),
        exit: if failed {
            Exit::TASK_FAILED
        } else {
            report.exit
        },
        silent: context.flags().json,
    })
}

/// `urepo stack down`: stops the stacks, and with `--volumes` deletes their
/// data once the person has confirmed.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
async fn down(arguments: DownArguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let stacks = context.stacks().await?;
    let dry_run = arguments.dry_run.get();
    let volumes = if arguments.volumes {
        if dry_run == DryRun::Off {
            let question = "stopping with --volumes deletes the data of the stacks";
            arguments
                .yes
                .confirmation()
                .ask(context.sys(), || {
                    let mut stderr = io::stderr().lock();
                    let _shown = write!(stderr, "{question}. Type yes to continue: ")
                        .and_then(|()| stderr.flush());
                })
                .map_err(|reason| match reason {
                    Reason::NoTerminal => Refused::NoTerminal {
                        question: question.to_owned(),
                    },
                    _ => Refused::Declined,
                })?;
        }
        Volumes::DeleteConfirmed
    } else {
        Volumes::Keep
    };
    let view = stacks
        .down(arguments.project.as_deref(), volumes, dry_run)
        .await?;
    context.report(&view)
}

/// Writes what the stacks print as compose prints it, each line after its
/// service: on standard output, or with `--json` on standard error.
struct Passed {
    json: bool,
}

impl Passed {
    const fn new(context: &Context<'_>) -> Self {
        Self {
            json: context.flags().json,
        }
    }
}

impl StackObserver for Passed {
    #[expect(
        clippy::disallowed_methods,
        reason = "the command writes its own standard streams, the one exception to the seam"
    )]
    fn output(&self, chunk: Chunk) {
        let _ = if self.json {
            io::stderr().lock().write_all(&chunk.bytes)
        } else {
            io::stdout().lock().write_all(&chunk.bytes)
        };
    }
}

/// The projects a compose call covers and the call, with whether it ran.
fn commands(
    projects: &[urepo_old_core::model::ProjectName],
    dry_run: DryRun,
    command: &[String],
) -> String {
    let projects: Vec<String> = projects.iter().map(ToString::to_string).collect();
    let verb = match dry_run {
        DryRun::On => "would run",
        DryRun::Off => "ran",
    };
    table::fields([("stacks", projects.join(", ")), (verb, command.join(" "))])
}

/// How following the stacks ended, as a sentence.
fn ended(ending: &FollowEnding) -> String {
    match ending {
        FollowEnding::Stopped => "stopped: every service ended".to_owned(),
        FollowEnding::Failed { reason } => format!("stopped following: {reason}"),
    }
}

impl View for StackUpView {
    fn text(&self) -> String {
        let mut sections = vec![table::fields([
            ("worktree", self.worktree.identifier.clone()),
            ("folder", self.worktree.folder.display().to_string()),
            ("compose", self.worktree.compose_project.clone()),
        ])];
        if let Some(block) = &self.block {
            sections.push(format!("ports  {}-{}", block.first, block.last));
        }
        if !self.ports.is_empty() {
            let mut ports = Table::new(["port", "project", "name", "number"]);
            for port in &self.ports {
                ports.push([
                    port.variable.clone(),
                    port.project.to_string(),
                    port.name.to_string(),
                    port.port.to_string(),
                ]);
            }
            sections.push(ports.render());
        }
        sections.push(commands(&self.projects, self.dry_run, &self.command));
        if let Some(failure) = &self.failure {
            let mut text = format!("the stacks failed to start: {}", failure.reason);
            if !failure.output.trim().is_empty() {
                text.push_str(&format!("\n{}", failure.output.trim_end()));
            }
            sections.push(text);
        }
        sections.join("\n\n")
    }
}

impl View for StackDownView {
    fn text(&self) -> String {
        let deleted = match (self.volumes, self.dry_run) {
            (Volumes::Keep, _) => "the volumes are kept",
            (Volumes::DeleteConfirmed, DryRun::On) => "the volumes would be deleted",
            (Volumes::DeleteConfirmed, DryRun::Off) => "the volumes are deleted",
        };
        format!(
            "worktree  {}\n{deleted}\n\n{}",
            self.worktree.identifier,
            commands(&self.projects, self.dry_run, &self.command)
        )
    }
}

impl View for StackStatusView {
    fn text(&self) -> String {
        if self.services.is_empty() {
            return format!("no service of {} is running", self.worktree.compose_project);
        }
        let mut table = Table::new(["service", "state", "health", "address"]);
        for service in &self.services {
            table.push([
                service.name.clone(),
                service.state.clone(),
                service.health.clone().unwrap_or_default(),
                service.addresses.join(", "),
            ]);
        }
        table.render()
    }
}

/// The command a dry run would follow the stack with, or how following
/// ended.
impl View for StackLogsView {
    fn text(&self) -> String {
        format!("{}  {}", self.project, ended(&self.ending))
    }
}

#[cfg(test)]
mod tests {
    use urepo_old_core::{ExitStatus, Exits};

    use super::*;

    #[test]
    fn logs_that_stopped_following_on_a_refusal_say_why_and_exit_1() {
        let view = StackLogsView {
            v: 1,
            project: "hub/db".parse().unwrap(),
            command: vec!["docker".to_owned()],
            ending: FollowEnding::Failed {
                reason: "`docker compose logs --follow` exited with status 1".to_owned(),
            },
        };
        assert_eq!(view.exit_status(), ExitStatus::TaskFailed);
        assert_eq!(
            view.text(),
            "hub/db  stopped following: `docker compose logs --follow` exited with status 1"
        );
    }
}
