//! The `config` group: the configuration as urepo resolved it, and its checks.

use std::fmt::Write as _;
use std::path::Path;

use clap::{Args, Subcommand};
use urepo_old_core::check::Generated;
use urepo_old_core::check::{CheckStatus, ConfigCheckView};
use urepo_old_core::config::ConfigShowView;
use urepo_old_core::init::{
    ConfigInitRequest, ConfigInitView, ConfigWorkflowsView, FileAction, WorkflowAction,
};
use urepo_old_core::model::{DryRun, StoreCredentials, Version, relative_path, words};
use urepo_old_core::{check, init};
use urepo_old_ext::Github;

use crate::context::Context;
use crate::exit::Exit;
use crate::flags::DryRunFlag;
use crate::table::{self, Table};
use crate::view::{Report, View};

/// The arguments of `urepo config`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The commands of the `config` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// Print the workspace's name, its pinned urepo, its store and its environments.
    Show,
    /// Create the root file and the `.urepo` folder of a new workspace in this folder.
    Init {
        /// The workspace's name; the folder's own name by default.
        #[arg(long)]
        name: Option<String>,
        /// Write workflows that reach the store with static keys from secrets,
        /// for a bucket that takes no AWS IAM role, such as Cloudflare R2.
        #[arg(long)]
        store_keys: bool,
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Write the GitHub Actions workflows again from the configuration.
    Workflows {
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Validate every file, the graph, the tools, the lock, and the generated workflows, offline.
    Check,
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    match arguments.action {
        Action::Show => context.report(&context.configuration()?.config_show()),
        Action::Init {
            name,
            store_keys,
            dry_run,
        } => {
            let version = Version::urepo();
            let credentials = if store_keys {
                StoreCredentials::Keys
            } else {
                StoreCredentials::Roles
            };
            let files = Github::first_workflows(credentials);
            let setup = Github::setup(credentials);
            let request = ConfigInitRequest {
                name: name.as_deref(),
                version: &version,
                credentials,
                files: &files,
                setup: &setup,
                dry_run: dry_run.get(),
            };
            let view = init::workspace(context.session(), &request).await?;
            context.report(&view)
        }
        Action::Workflows { dry_run } => {
            let files = Github::workflows(context.sys(), context.graph().await?)?;
            let view = init::workflows(context.session(), &files, dry_run.get())?;
            context.report(&view)
        }
        Action::Check => {
            // A graph that does not resolve is the graph check's to report,
            // and no workflow comes from it.
            let workflows = match context.graph().await {
                Ok(graph) => {
                    Some(Github::workflows(context.sys(), graph).map_err(|error| error.to_string()))
                }
                Err(_) => None,
            };
            let generated = workflows.as_ref().map(|files| Generated {
                command: Github::WORKFLOWS_COMMAND,
                files: files.as_deref().map_err(String::as_str),
            });
            let view = check::workspace(context.session(), generated.as_ref()).await?;
            context.report(&view)
        }
    }
}

impl View for ConfigShowView {
    fn text(&self) -> String {
        let mut text = table::fields([
            ("workspace", self.name.to_string()),
            ("urepo", self.urepo.to_string()),
            (
                "store",
                format!(
                    "keep {}{}",
                    self.store.keep,
                    self.store
                        .remote
                        .as_ref()
                        .map_or_else(String::new, |remote| format!(", remote {remote}")),
                ),
            ),
        ]);
        if !self.environments.is_empty() {
            let mut environments = Table::new(["environment", "source", "after", "auto"]);
            for environment in &self.environments {
                environments.push([
                    environment.name.to_string(),
                    environment.source.clone().unwrap_or_default(),
                    environment
                        .after
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    if environment.auto { "yes" } else { "no" }.to_owned(),
                ]);
            }
            text.push_str(&format!("\n\n{}", environments.render()));
        }
        text
    }
}

impl View for ConfigInitView {
    fn text(&self) -> String {
        let (verb, left) = match self.dry_run {
            DryRun::Off => ("created", "left alone"),
            DryRun::On => ("would create", "would leave alone"),
        };
        let mut entries = Table::new(["path", "outcome"]);
        for entry in &self.entries {
            let outcome = match entry.action {
                FileAction::Create => verb,
                FileAction::LeaveAlone => left,
            };
            entries.push([relative_path::slashed(&entry.path), outcome.to_owned()]);
        }
        let mut text = format!(
            "workspace  {}\nfolder     {}\n\n{}",
            self.name,
            self.folder.display(),
            entries.render()
        );
        if !self.setup.is_empty() {
            text.push_str("\n\nbefore the check workflow runs:");
            for step in &self.setup {
                text.push_str(&format!("\n- {step}"));
            }
        }
        text
    }
}

impl View for ConfigWorkflowsView {
    fn text(&self) -> String {
        let mut entries = Table::new(["path", "outcome"]);
        for entry in &self.entries {
            let outcome = match (entry.action, self.dry_run) {
                (WorkflowAction::Unchanged, _) => "unchanged",
                (WorkflowAction::Create, DryRun::Off) => "created",
                (WorkflowAction::Create, DryRun::On) => "would create",
                (WorkflowAction::Update, DryRun::Off) => "updated",
                (WorkflowAction::Update, DryRun::On) => "would update",
            };
            entries.push([relative_path::slashed(&entry.path), outcome.to_owned()]);
        }
        entries.render()
    }
}

impl View for ConfigCheckView {
    fn text(&self) -> String {
        let mut table = Table::new(["file", "status"]);
        for file in &self.files {
            let status = if file.problems.is_empty() {
                Exit::SUCCESS.word().to_owned()
            } else {
                format!(
                    "{} ({})",
                    Exit::INVALID.word(),
                    words::count(file.problems.len(), "problem", "problems")
                )
            };
            table.push([file.path.display().to_string(), status]);
        }
        let mut text = table.render();
        if !self.checks.is_empty() {
            let mut checks = Table::new(["check", "status"]);
            for check in &self.checks {
                let status = match check.status {
                    CheckStatus::Passed => Exit::SUCCESS.word().to_owned(),
                    CheckStatus::Failed => format!(
                        "{} ({})",
                        Exit::INVALID.word(),
                        words::count(check.problems.len(), "problem", "problems")
                    ),
                };
                checks.push([check.name.as_str().to_owned(), status]);
            }
            text.push_str(&format!("\n\n{}", checks.render()));
        }
        if self.problems > 0 {
            text.push_str(&format!(
                "\n\n{}:",
                words::count(self.problems, "problem", "problems")
            ));
            text.push_str(&problem_list(self.files.iter().flat_map(|file| {
                file.problems.iter().map(|problem| Located {
                    path: &file.path,
                    line: problem.line,
                    message: &problem.message,
                })
            })));
            text.push_str(&problem_list(self.checks.iter().flat_map(|check| {
                check.problems.iter().map(|message| Located {
                    path: Path::new(check.name.as_str()),
                    line: None,
                    message,
                })
            })));
        }
        text
    }
}

/// One problem of a file: the line it is on, when it has one, and its sentence.
#[derive(Clone, Copy, Debug)]
struct Located<'problem> {
    path: &'problem Path,
    line: Option<usize>,
    message: &'problem str,
}

/// The problems as a bulleted list, each after a line break, as `path:line: sentence`.
fn problem_list<'problem>(problems: impl IntoIterator<Item = Located<'problem>>) -> String {
    let mut list = String::new();
    for problem in problems {
        let _ = write!(list, "\n  - {}", problem.path.display());
        if let Some(line) = problem.line {
            let _ = write!(list, ":{line}");
        }
        let _ = write!(list, ": {}", problem.message);
    }
    list
}
