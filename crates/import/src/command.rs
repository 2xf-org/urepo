//! The `urepo-import` command: its arguments, the session it imports in, and
//! its view as text or as one JSON document, as `urepo` prints its own.

use std::error::Error as _;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::sync::LazyLock;

use clap::{Parser, Subcommand};
use serde::Serialize;
use urepo_core::extension::ExtensionCatalog;
use urepo_core::model::{DryRun, ExtensionName};
use urepo_core::session::{Outside, Session};
use urepo_core::{ExitStatus, Exits as _, Fault as _};
use urepo_ext::Compose;
use urepo_sys::Sys;

use crate::import_error::ImportError;
use crate::import_view::{ChangeAction, ImportView, Outcome};
use crate::mise;
use crate::text::{self, Table};

/// The names of the extensions compiled into `urepo`, which find the projects.
static BUILT_IN_NAMES: LazyLock<Vec<ExtensionName>> = LazyLock::new(urepo_ext::built_in_names);

/// The program that runs stacks, which an import never starts.
static STACKS: LazyLock<Compose> = LazyLock::new(Compose::new);

/// The `urepo-import` command.
#[derive(Debug, Parser)]
#[command(
    name = "urepo-import",
    bin_name = "urepo-import",
    version,
    about = "Translate another tool's files into urepo's, once"
)]
struct Arguments {
    /// Print one JSON document on standard output and everything else on standard error.
    #[arg(long, global = true)]
    json: bool,
    /// Print what would happen and change nothing.
    #[arg(long, global = true)]
    dry_run: bool,
    /// Act in this folder instead of the current one.
    #[arg(short = 'C', value_name = "FOLDER", global = true)]
    folder: Option<PathBuf>,
    /// Print only failures.
    #[arg(long, global = true)]
    quiet: bool,
    #[command(subcommand)]
    source: Source,
}

/// The tools whose files `urepo-import` reads.
#[derive(Clone, Copy, Debug, Subcommand)]
enum Source {
    /// Translate the `mise.toml` of the workspace and of its projects into tools, variables and tasks, and leave the `mise.toml` as it is.
    Mise,
}

/// The document `--json` prints when the import fails.
#[derive(Debug, Serialize)]
struct FailureView {
    v: u32,
    error: String,
}

/// Parses the process arguments, imports in `sys`, prints the view, and
/// returns the process exit status.
///
/// The view goes to standard output, as text or with `--json` as one JSON
/// document. An error goes to standard error as `error: <message>`; with
/// `--json` it is also a JSON document on standard output.
///
/// # Panics
///
/// Never: the view and a failure are JSON.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub async fn main(sys: &dyn Sys) -> u8 {
    let arguments = match Arguments::try_parse() {
        Ok(arguments) => arguments,
        Err(error) => return refuse(&error),
    };
    let mut stdout = io::stdout().lock();
    match import(sys, &arguments).await {
        Ok(view) => {
            let exit = view.exit_status();
            let body = if arguments.json {
                serde_json::to_string_pretty(&view).expect("the view is JSON")
            } else if arguments.quiet && exit == ExitStatus::Success {
                return exit.code();
            } else {
                text(&view)
            };
            if writeln!(stdout, "{body}").is_err() {
                return ExitStatus::Failed.code();
            }
            exit.code()
        }
        Err(error) => {
            let message = message(&error);
            if arguments.json {
                let failure = FailureView {
                    v: 1,
                    error: message.clone(),
                };
                let document = serde_json::to_string_pretty(&failure).expect("a failure is JSON");
                let _ = writeln!(stdout, "{document}");
            }
            let _ = writeln!(io::stderr().lock(), "error: {message}");
            error.exit_status().code()
        }
    }
}

/// Prints what clap says of arguments it rejects, or of `--help` and
/// `--version`, and returns the exit status.
fn refuse(error: &clap::Error) -> u8 {
    let _ = error.print();
    if error.use_stderr() {
        ExitStatus::Invalid.code()
    } else {
        ExitStatus::Success.code()
    }
}

/// Runs the import the arguments ask for, in the workspace that holds the
/// folder `-C` names or the current one.
async fn import(sys: &dyn Sys, arguments: &Arguments) -> Result<ImportView, ImportError> {
    let current = sys.current_folder().map_err(urepo_core::Error::from)?;
    let folder = match &arguments.folder {
        Some(folder) => current.join(folder),
        None => current,
    };
    let catalog = ExtensionCatalog {
        built_in_names: &BUILT_IN_NAMES,
        built_in: &urepo_ext::built_in,
        available: &urepo_ext::available,
    };
    let session = Session::open(sys, &folder, catalog, Outside { stacks: &*STACKS });
    match arguments.source {
        Source::Mise => mise::mise_workspace(&session, DryRun::from(arguments.dry_run)).await,
    }
}

/// What `error` says, then each cause it does not already state.
fn message(error: &ImportError) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !message.contains(&cause_text) {
            message.push_str(": ");
            message.push_str(&cause_text);
        }
        source = cause.source();
    }
    message
}

/// The view as text: the summary, then what is left to port, the renamed
/// tasks and the files written.
fn text(view: &ImportView) -> String {
    let (written, edited) = match view.dry_run {
        DryRun::Off => ("written", "edited"),
        DryRun::On => ("would be written", "would be edited"),
    };
    let summary = &view.summary;
    let mut rows = vec![
        (
            "translated",
            format!(
                "{} tasks, {} tools, {} variables",
                summary.tasks_translated, summary.tools_translated, summary.variables_translated
            ),
        ),
        (
            "to port",
            format!(
                "{} tasks, {} tools, {} variables",
                summary.tasks_to_port, summary.tools_to_port, summary.variables_to_port
            ),
        ),
    ];
    if summary.already_present > 0 {
        rows.push(("already there", summary.already_present.to_string()));
    }
    if !summary.tools_missing_from_catalog.is_empty() {
        rows.push((
            "not in the catalog",
            text::list(&summary.tools_missing_from_catalog),
        ));
    }
    let mut sections = vec![format!("{}\n{}", text::fields(rows), summary.closing)];

    let mut to_port = Table::new(["entry", "source", "reason"]);
    let entries = view
        .tools
        .iter()
        .map(|entry| {
            (
                format!("tool {}", entry.tool),
                &entry.source,
                &entry.outcome,
            )
        })
        .chain(view.variables.iter().map(|entry| {
            (
                format!("variable {}", entry.variable),
                &entry.source,
                &entry.outcome,
            )
        }))
        .chain(view.tasks.iter().map(|entry| {
            (
                format!("task {}", entry.task),
                &entry.source,
                &entry.outcome,
            )
        }));
    for (name, source, outcome) in entries {
        if let Outcome::ToPort { reason } = outcome {
            to_port.push([name, source.display().to_string(), reason.clone()]);
        }
    }
    if summary.remaining > 0 {
        sections.push(to_port.render());
    }
    if !view.renames.is_empty() {
        let mut renames = Table::new(["renamed task", "address"]);
        for rename in &view.renames {
            renames.push([rename.task.clone(), rename.address.clone()]);
        }
        sections.push(renames.render());
    }
    if !view.files.is_empty() {
        let mut files = Table::new(["file", "outcome"]);
        for file in &view.files {
            let outcome = match file.action {
                ChangeAction::Create => written,
                ChangeAction::Edit => edited,
            };
            files.push([file.path.display().to_string(), outcome.to_owned()]);
        }
        sections.push(files.render());
    }
    sections.join("\n\n")
}
