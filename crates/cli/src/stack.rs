//! The `stack` group: the services of a project on this machine, and the
//! shortcut `urepo up`.

use std::io::{self, Write as _};

use clap::{Args, Subcommand};
use urepo_core::model::{DryRun, ProjectName};
use urepo_core::run::Reason;
use urepo_core::stack::{
    FollowEnding, StackCommands, StackDownView, StackLogsView, StackObserver, StackStatusView,
    StackUpView, Volumes,
};
use urepo_sys::Chunk;

use crate::context::Context;
use crate::exit::Exit;
use crate::flags::{DryRunFlag, YesFlag};
use crate::progress::{Destination, LineWriter};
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
    /// Stop one stack, or every stack of this worktree.
    Down(DownArguments),
    /// Print the running services, their health and their addresses.
    Status,
    /// Follow the output of one stack.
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
            let observer = Prefixed::new(context);
            let logged = stacks.logs(&project, &observer, DryRun::Off).await;
            observer.finish();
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
    let observer = Prefixed::new(context);
    let followed = view.followed();
    let endings = stacks.follow(&followed, &observer).await;
    observer.finish();
    let endings = endings?;
    let mut lines = Vec::with_capacity(endings.len());
    for (project, ending) in followed.iter().zip(&endings) {
        lines.push(format!("{project}  {}", ended(ending)));
    }
    let failed = endings
        .iter()
        .any(|ending| matches!(ending, FollowEnding::Failed { .. }));
    Ok(Report {
        body: lines.join("\n"),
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

/// Writes what stacks print, each line after the name of its project.
struct Prefixed {
    lines: LineWriter<ProjectName>,
}

impl Prefixed {
    const fn new(context: &Context<'_>) -> Self {
        let destination = if context.flags().json {
            Destination::Stderr
        } else {
            Destination::Stdout
        };
        Self {
            lines: LineWriter::new(destination),
        }
    }

    fn finish(&self) {
        self.lines.finish();
    }
}

impl StackObserver for Prefixed {
    fn output(&self, project: &ProjectName, chunk: Chunk) {
        self.lines.push(project, &chunk.bytes);
    }
}

/// The commands of each stack, one row for each, with what happens to them.
fn commands(stacks: &[StackCommands], verb: &str) -> String {
    let mut table = Table::new(["project", "outcome", "command"]);
    for stack in stacks {
        for command in &stack.commands {
            table.push([
                stack.project.to_string(),
                verb.to_owned(),
                command.join(" "),
            ]);
        }
    }
    table.render()
}

/// How following a stack ended, as a sentence.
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
        let verb = match self.dry_run {
            DryRun::On => "would run",
            DryRun::Off => "ran",
        };
        sections.push(format!(
            "network  `{}`, then `{}` only when it is missing",
            self.network.find.join(" "),
            self.network.create.join(" ")
        ));
        sections.push(commands(&self.stacks, verb));
        if let Some(failure) = &self.failure {
            let mut text = format!(
                "the stack of `{}` failed to {}: {}",
                failure.project, failure.step, failure.reason
            );
            if !failure.output.trim().is_empty() {
                text.push_str(&format!("\n{}", failure.output.trim_end()));
            }
            if !self.started.is_empty() {
                let started: Vec<String> = self.started.iter().map(ToString::to_string).collect();
                text.push_str(&format!("\nthese stacks stay up: {}", started.join(", ")));
            }
            sections.push(text);
        }
        sections.join("\n\n")
    }
}

impl View for StackDownView {
    fn text(&self) -> String {
        let verb = match self.dry_run {
            DryRun::On => "would run",
            DryRun::Off => "ran",
        };
        let deleted = match (self.volumes, self.dry_run) {
            (Volumes::Keep, _) => "the volumes are kept",
            (Volumes::DeleteConfirmed, DryRun::On) => "the volumes would be deleted",
            (Volumes::DeleteConfirmed, DryRun::Off) => "the volumes are deleted",
        };
        format!(
            "worktree  {}\n{deleted}\n\n{}",
            self.worktree.identifier,
            commands(&self.stacks, verb)
        )
    }
}

impl View for StackStatusView {
    fn text(&self) -> String {
        if self.stacks.is_empty() {
            return "no stacks".to_owned();
        }
        let mut table = Table::new(["project", "service", "state", "health", "address"]);
        for stack in &self.stacks {
            if stack.services.is_empty() {
                table.push([
                    stack.project.to_string(),
                    "none running".to_owned(),
                    String::new(),
                    String::new(),
                    String::new(),
                ]);
            }
            for service in &stack.services {
                table.push([
                    stack.project.to_string(),
                    service.name.clone(),
                    service.state.clone(),
                    service.health.clone().unwrap_or_default(),
                    service.addresses.join(", "),
                ]);
            }
        }
        table.render()
    }
}

/// The command a dry run would follow the stack with, or how following
/// ended.
impl View for StackLogsView {
    fn text(&self) -> String {
        match &self.ending {
            None => format!("{}  {}", self.project, self.command.join(" ")),
            Some(ending) => format!("{}  {}", self.project, ended(ending)),
        }
    }
}

#[cfg(test)]
mod tests {
    use urepo_core::{ExitStatus, Exits};

    use super::*;

    #[test]
    fn logs_that_stopped_following_on_a_refusal_say_why_and_exit_1() {
        let view = StackLogsView {
            v: 1,
            dry_run: DryRun::Off,
            project: "hub/db".parse().unwrap(),
            compose_project: "urepo-shop-ab12cd34-hub_2fdb".to_owned(),
            command: vec!["docker".to_owned()],
            ending: Some(FollowEnding::Failed {
                reason: "`docker compose logs --follow` exited with status 1".to_owned(),
            }),
        };
        assert_eq!(view.exit_status(), ExitStatus::TaskFailed);
        assert_eq!(
            view.text(),
            "hub/db  stopped following: `docker compose logs --follow` exited with status 1"
        );
    }
}
