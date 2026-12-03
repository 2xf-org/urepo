//! The `task` group: running tasks, saying why one is stale, listing them and
//! the graph between them, and the shortcut `urepo run`.

use clap::{Args, Subcommand};
use serde_json::Value;
use urepo_core::graph::TaskGraphView;
use urepo_core::model::{DryRun, words};
use urepo_core::run::{
    FailurePolicy, InputChangeKind, KeyChange, Reason, StoreUse, TaskListView, TaskRunRequest,
    TaskRunView, TaskState, TaskWhyView,
};

use crate::context::Context;
use crate::names;
use crate::progress::{self, Progress};
use crate::table::{self, Table};
use crate::view::{Report, View};

/// The arguments of `urepo task`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The arguments of `urepo task run`, which `urepo run` takes too.
#[derive(Args, Debug)]
pub(crate) struct RunArguments {
    /// The task's name, such as `build`, which runs in every selected project that has it; names joined by commas, such as `format,lint,test`, run each.
    task: String,
    /// A project such as `hub/api`, or `hub` for it and everything below, and `hub+` with what they depend on; the project of the current folder by default.
    target: Option<String>,
    /// Run every task again, ignoring the store; each success is still recorded.
    #[arg(long)]
    all: bool,
    /// Stop at the first failure and block every task that has not finished.
    #[arg(long)]
    fail_fast: bool,
    /// Arguments for the last command of each named task, after `--`; the run records nothing.
    #[arg(last = true)]
    arguments: Vec<String>,
}

/// The commands of the `task` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// Run a task and what it waits for, each where it is stale.
    Run(RunArguments),
    /// Say why a task is stale or current, and what changed since it last ran here.
    Why {
        /// The task, such as `hub/api:test`.
        task: String,
    },
    /// List the tasks of a project, of the projects below it, or of the current folder, with whether each is current.
    List {
        /// A project such as `hub/api`, or `hub` for it and everything below.
        target: Option<String>,
    },
    /// Show which tasks wait for which.
    Graph {
        /// A project such as `hub/api`, or `hub` for it and everything below.
        target: Option<String>,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    match arguments.action {
        Action::Run(arguments) => run_task(arguments, context).await,
        Action::Why { task } => {
            let view = context
                .scheduler()
                .await?
                .task_why(context.sys(), &task)
                .await?;
            context.report(&view)
        }
        Action::List { target } => {
            let view = context
                .scheduler()
                .await?
                .task_list(context.sys(), target.as_deref(), context.folder())
                .await?;
            context.report(&view)
        }
        Action::Graph { target } => {
            let view = context
                .graph()
                .await?
                .task_graph(target.as_deref(), context.folder())?;
            context.report(&view)
        }
    }
}

/// `urepo task run`: the tasks are shown as they run, and the view ends the
/// command.
pub(crate) async fn run_task(
    arguments: RunArguments,
    context: &Context<'_>,
) -> anyhow::Result<Report> {
    let scheduler = context.scheduler().await?;
    let options = TaskRunRequest {
        store: if arguments.all {
            StoreUse::Ignore
        } else {
            StoreUse::Use
        },
        dry_run: context.dry_run(),
        arguments: arguments.arguments,
        confirmation: context.confirmation(),
        failure: if arguments.fail_fast {
            FailurePolicy::Stop
        } else {
            FailurePolicy::Continue
        },
    };
    let progress = Progress::new(context);
    let ran = scheduler
        .task_run(
            context.sys(),
            &arguments.task,
            arguments.target.as_deref(),
            context.folder(),
            &options,
            &progress,
        )
        .await;
    progress.finish();
    let view = ran?;
    progress::warn(&view.remote_problems);
    context.report_with_text(&view, || {
        if view.dry_run == DryRun::Off && progress.shown_on_the_terminal() {
            closing_text(&view)
        } else {
            view.text()
        }
    })
}

/// What ends a run a person watched on the terminal, where each task's line
/// was just written: the failures with the tail of their output, then how
/// many tasks ended in each state.
fn closing_text(view: &TaskRunView) -> String {
    let mut sections = Vec::new();
    if view.partial {
        sections.push(
            "arguments after -- made this run partial: nothing it did is recorded".to_owned(),
        );
    }
    for report in &view.tasks {
        match report.state {
            TaskState::Failed => {
                let output = report.output.as_deref().unwrap_or_default();
                let mut section = format!("{} failed: {}", report.task, report.reason);
                for line in output.lines() {
                    section.push_str("\n  ");
                    section.push_str(line);
                }
                sections.push(section);
            }
            TaskState::Blocked => sections.push(format!("{} {}", report.task, report.reason)),
            _ => {}
        }
    }
    let mut counts: Vec<(TaskState, usize)> = Vec::new();
    for report in &view.tasks {
        match counts.iter_mut().find(|(state, _)| *state == report.state) {
            Some((_, count)) => *count += 1,
            None => counts.push((report.state, 1)),
        }
    }
    let counts: Vec<String> = counts
        .iter()
        .map(|(state, count)| format!("{count} {state}"))
        .collect();
    sections.push(counts.join(", "));
    sections.join("\n\n")
}

/// The table of a run, a line for each task, and the tail of the output of
/// each task that failed under it.
impl View for TaskRunView {
    fn text(&self) -> String {
        let mut sections = Vec::new();
        if self.dry_run == DryRun::On {
            sections.push("dry run: nothing ran and nothing was written".to_owned());
        }
        if self.partial {
            sections.push(
                "arguments after -- made this run partial: nothing it did is recorded".to_owned(),
            );
        }
        let mut table = Table::new(["task", "state", "time", "why"]);
        for report in &self.tasks {
            let why = match report.state {
                TaskState::Ran | TaskState::Current => String::new(),
                _ => report.reason.to_string(),
            };
            table.push([
                report.task.to_string(),
                report.state.to_string(),
                report.milliseconds.map(words::duration).unwrap_or_default(),
                why,
            ]);
        }
        sections.push(table.render());
        for report in &self.tasks {
            if let Some(output) = report.output.as_deref().filter(|output| !output.is_empty()) {
                let indented: Vec<String> =
                    output.lines().map(|line| format!("  {line}")).collect();
                sections.push(format!("{} failed:\n{}", report.task, indented.join("\n")));
            }
        }
        sections.join("\n\n")
    }
}

impl View for TaskWhyView {
    fn text(&self) -> String {
        let mut rows = vec![
            ("task", self.task.to_string()),
            ("state", self.state.to_string()),
            ("reason", self.reason.to_string()),
        ];
        if let Some(key) = &self.key {
            rows.push(("key", names::short_hash(key)));
        }
        if let Some(record) = &self.record {
            rows.push((
                "record",
                format!(
                    "ran in {} on {} with urepo {}",
                    words::duration(u64::try_from(record.seconds.as_millis()).unwrap_or(u64::MAX)),
                    record.runner,
                    record.urepo
                ),
            ));
        }
        if let Some(failure) = &self.failure {
            let how = urepo_sys::Exit {
                status: failure.status,
            };
            rows.push(("failure", format!("the last run with this key {how}")));
        }
        let mut sections = vec![table::fields(rows)];
        match (&self.state, &self.reason) {
            (TaskState::Stale, _) => sections.push(changes_text(self)),
            (TaskState::Waiting, Reason::Waiting { on }) if self.previous.is_some() => {
                sections.push(changes_text(self));
                sections.push(format!(
                    "after and images wait for the outputs of {}",
                    names::list(on)
                ));
            }
            _ => {}
        }
        sections.join("\n\n")
    }
}

/// What changed since this machine last saw the task, as a section.
fn changes_text(view: &TaskWhyView) -> String {
    if view.previous.is_none() {
        return "the task has not run or been current on this machine, so there is nothing to compare".to_owned();
    }
    if view.changes.is_empty() && view.files.is_empty() {
        return if view.state == TaskState::Waiting {
            "nothing known yet changed since the task last ran on this machine".to_owned()
        } else {
            "nothing changed since the task last ran on this machine".to_owned()
        };
    }
    let mut sections = Vec::new();
    if !view.changes.is_empty() {
        let mut table = Table::new(["changed", "before", "after"]);
        for KeyChange {
            field,
            before,
            after,
        } in &view.changes
        {
            table.push([field.clone(), shown(before.as_ref()), shown(after.as_ref())]);
        }
        sections.push(table.render());
    }
    if !view.files.is_empty() {
        let mut table = Table::new(["input file", "change"]);
        for file in &view.files {
            let change = match file.change {
                InputChangeKind::Added => "added",
                InputChangeKind::Removed => "removed",
                InputChangeKind::Modified => "modified",
            };
            table.push([file.path.clone(), change.to_owned()]);
        }
        sections.push(table.render());
    }
    sections.join("\n\n")
}

/// A value of the key document in one line: a string as it is, anything else
/// as JSON, and an absent one as `none`, with `b3:` hashes shortened to their
/// last 7 hex digits.
fn shown(value: Option<&Value>) -> String {
    match value {
        None => "none".to_owned(),
        Some(Value::String(text)) => names::shorten_hashes(text),
        Some(value) => names::shorten_hashes(&value.to_string()),
    }
}

/// The table of tasks, then a line for each task that is waiting, not
/// applicable or whose key is unknown, saying why.
impl View for TaskListView {
    fn text(&self) -> String {
        let mut table = Table::new(["task", "state", "supplier", "description"]);
        for status in &self.tasks {
            table.push([
                status.entry.task.to_string(),
                status.state.to_string(),
                status.entry.supplier.id().to_owned(),
                status.entry.description.clone().unwrap_or_default(),
            ]);
        }
        let mut sections = vec![table.render()];
        let explained: Vec<String> = self
            .tasks
            .iter()
            .filter(|status| {
                matches!(
                    status.state,
                    TaskState::Waiting | TaskState::NotApplicable | TaskState::KeyUnknown
                )
            })
            .map(|status| format!("{} {}", status.entry.task, status.reason))
            .collect();
        if !explained.is_empty() {
            sections.push(explained.join("\n"));
        }
        sections.join("\n\n")
    }
}

/// One line for each task, after the tasks it waits for, so that reading
/// down the page never meets a task before what it needs. A task a selected
/// task waits for, which the target did not select, is marked `no`.
impl View for TaskGraphView {
    fn text(&self) -> String {
        let mut table = Table::new(["task", "selected", "after"]);
        for node in &self.nodes {
            let waits_for: Vec<String> = self
                .edges
                .iter()
                .filter(|edge| edge.to == node.task)
                .map(|edge| edge.from.to_string())
                .collect();
            table.push([
                node.task.to_string(),
                if node.selected { "yes" } else { "no" }.to_owned(),
                waits_for.join(", "),
            ]);
        }
        table.render()
    }
}

#[cfg(test)]
mod tests {
    use urepo_core::run::{Reason, RunOutcome, TaskReport};

    use super::*;

    fn report(task: &str, state: TaskState, reason: Reason, output: Option<&str>) -> TaskReport {
        TaskReport {
            task: task.parse().expect("an address"),
            state,
            reason,
            key: None,
            milliseconds: None,
            local: false,
            output: output.map(str::to_owned),
        }
    }

    #[test]
    fn the_close_of_a_watched_run_repeats_only_failures_and_counts() {
        let view = TaskRunView {
            v: 1,
            dry_run: DryRun::Off,
            partial: false,
            tasks: vec![
                report("a:build", TaskState::Ran, Reason::Unrecorded, None),
                report("b:build", TaskState::Current, Reason::Recorded, None),
                report(
                    "c:test",
                    TaskState::Failed,
                    Reason::Exited { status: Some(3) },
                    Some("oops"),
                ),
                report(
                    "c:lint",
                    TaskState::Blocked,
                    Reason::Blocked {
                        by: "c:test".parse().expect("an address"),
                    },
                    None,
                ),
                report("d:build", TaskState::Ran, Reason::Unrecorded, None),
            ],
            outcome: RunOutcome::Failed,
            remote_problems: Vec::new(),
        };
        assert_eq!(
            closing_text(&view),
            "c:test failed: exited with status 3\n  oops\n\n\
             c:lint waits for c:test, which did not succeed\n\n\
             2 ran, 1 current, 1 failed, 1 blocked"
        );
    }
}
