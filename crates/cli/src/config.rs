//! The `config` group: the configuration as urepo resolved it, and its checks.

use std::fmt::Write as _;
use std::path::Path;

use clap::{Args, Subcommand};
use urepo_core::check::{CheckStatus, ConfigCheckRequest, ConfigCheckView, Strictness};
use urepo_core::graph::ConfigShowView;
use urepo_core::import::{ChangeAction, ConfigImportView, Outcome};
use urepo_core::init::{ConfigInitRequest, ConfigInitView, FileAction, StoreCredentials};
use urepo_core::model::{DryRun, Instances, Version, relative_path, words};
use urepo_core::{check, import, init};
use urepo_ext::{Docker, Github};

use crate::context::Context;
use crate::exit::Exit;
use crate::names;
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
    /// Print the configuration as urepo resolved it.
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
    },
    /// Validate every file, the lock, the tools, and GitHub release conditions.
    Check {
        /// Count each item that could not be checked, for want of a token or
        /// a permission, as a problem.
        #[arg(long)]
        strict: bool,
    },
    /// Translate another tool's files into urepo's.
    Import {
        #[command(subcommand)]
        from: Source,
    },
}

/// The tools `urepo config import` reads.
#[derive(Debug, Subcommand)]
enum Source {
    /// Translate the `mise.toml` of the workspace and of its projects into tools, variables and tasks, and leave the `mise.toml` as it is.
    Mise,
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    match arguments.action {
        Action::Show => {
            let graph = context.graph().await?;
            context.report(&graph.config_show(context.configuration()?))
        }
        Action::Init { name, store_keys } => {
            let version = Version::urepo();
            let files = init::default_files(if store_keys {
                StoreCredentials::Keys
            } else {
                StoreCredentials::Roles
            });
            let request = ConfigInitRequest {
                name: name.as_deref(),
                version: &version,
                files: &files,
                dry_run: context.dry_run(),
            };
            let view = init::workspace(context.session(), &request).await?;
            context.report(&view)
        }
        Action::Check { strict } => {
            let running = Version::urepo();
            let github = Github::new(context.folder());
            let docker = Docker::new(context.folder());
            let request = ConfigCheckRequest {
                running: &running,
                strictness: if strict {
                    Strictness::Strict
                } else {
                    Strictness::Lenient
                },
                conditions: &github,
                images: &docker,
            };
            let view = check::workspace(context.session(), &request).await?;
            context.report(&view)
        }
        Action::Import { from: Source::Mise } => {
            let view = import::mise_workspace(context.session(), context.dry_run()).await?;
            context.report(&view)
        }
    }
}

impl View for ConfigShowView {
    fn text(&self) -> String {
        let workspace = &self.workspace;
        let mut lines = vec![
            format!("workspace  {}", workspace.name),
            format!("folder     {}", workspace.folder.display()),
            format!("urepo      {}", workspace.urepo),
            format!("extensions {}", names::list(&workspace.extensions)),
            format!(
                "store      keep {}{}",
                workspace.store.keep,
                workspace
                    .store
                    .remote
                    .as_ref()
                    .map_or_else(String::new, |remote| format!(", remote {remote}")),
            ),
        ];
        if !workspace.tools.is_empty() {
            let mut table = Table::new(["tool", "version"]);
            for (tool, version) in &workspace.tools {
                table.push([tool.to_string(), version.to_string()]);
            }
            lines.push(format!("\n{}", table.render()));
        }
        if !workspace.environments.is_empty() {
            let mut table = Table::new(["environment", "source", "after", "approvals"]);
            for environment in &workspace.environments {
                table.push([
                    environment.name.to_string(),
                    environment.source.clone().unwrap_or_default(),
                    environment
                        .gates
                        .after
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    environment.gates.approvals.to_string(),
                ]);
            }
            lines.push(format!("\n{}", table.render()));
        }
        if !self.extensions.is_empty() {
            let mut table = Table::new(["local extension"]);
            for extension in &self.extensions {
                table.push([extension.name.to_string()]);
            }
            lines.push(format!("\n{}", table.render()));
        }
        if !self.releases.is_empty() {
            let mut table = Table::new(["pending release", "commit"]);
            for release in &self.releases {
                table.push([
                    format!("{}@{}", release.project, release.environment),
                    release.commit.to_string(),
                ]);
            }
            lines.push(format!("\n{}", table.render()));
        }
        if !self.projects.is_empty() {
            let mut table = Table::new(["project", "path", "origin"]);
            for project in &self.projects {
                table.push([
                    project.name.to_string(),
                    relative_path::shown(&relative_path::slashed(&project.folder)).to_owned(),
                    project.origin.to_string(),
                ]);
            }
            lines.push(format!("\n{}", table.render()));
        }
        let releases = release_tables(self);
        if !releases.is_empty() {
            lines.push(format!("\n{releases}"));
        }
        if !workspace.contracts.is_empty() {
            let mut table = Table::new(["contract", "paths", "binds", "check"]);
            for contract in workspace.contracts.values() {
                table.push([
                    contract.name.to_string(),
                    contract.paths.join(", "),
                    names::list(&contract.binds),
                    contract
                        .check
                        .as_ref()
                        .map_or_else(|| "none".to_owned(), ToString::to_string),
                ]);
            }
            lines.push(format!("\n{}", table.render()));
        }
        lines.join("\n")
    }
}

/// Each `[release.N]` table of each project: how it applies, its
/// instances, and the gate settings it changes from its environment's.
fn release_tables(view: &ConfigShowView) -> String {
    let mut table = Table::new(["release", "apply", "instances", "gates of its own"]);
    for project in &view.projects {
        for release in project.releases.values() {
            let apply = match (&release.extension, &release.apply) {
                (Some(extension), _) => format!("use {extension}"),
                (None, Some(command)) => command.clone(),
                (None, None) => String::new(),
            };
            let instances = match &release.instances {
                Instances::Unnamed => "1".to_owned(),
                Instances::Names(names) => names.len().to_string(),
                Instances::File(path) => format!("listed in {}", path.display()),
            };
            let environment = view
                .workspace
                .environments
                .iter()
                .find(|environment| environment.name == release.environment);
            let own = environment.map_or_else(Vec::new, |environment| {
                release.gates.differences(&environment.gates)
            });
            table.push([
                format!("{}@{}", project.name, release.environment),
                apply,
                instances,
                if own.is_empty() {
                    "none".to_owned()
                } else {
                    own.join("; ")
                },
            ]);
        }
    }
    if table.is_empty() {
        String::new()
    } else {
        table.render()
    }
}

impl View for ConfigInitView {
    fn text(&self) -> String {
        let (verb, left) = match self.dry_run {
            DryRun::Off => ("created", "left alone"),
            DryRun::On => ("would create", "would leave alone"),
        };
        let mut found = Table::new(["extension", "enabled", "projects"]);
        for extension in &self.detected {
            found.push([
                extension.extension.clone(),
                if extension.enabled { "yes" } else { "no" }.to_owned(),
                names::list(&extension.projects),
            ]);
        }
        let mut entries = Table::new(["path", "outcome"]);
        for entry in &self.entries {
            let outcome = match entry.action {
                FileAction::Create => verb,
                FileAction::LeaveAlone => left,
            };
            entries.push([entry.path.display().to_string(), outcome.to_owned()]);
        }
        let mut text = format!(
            "workspace  {}\nfolder     {}\n\n{}\n\n{}",
            self.name,
            self.folder.display(),
            found.render(),
            entries.render()
        );
        if !self.github_setup.is_empty() {
            text.push_str("\n\nbefore the check workflow runs:");
            for step in &self.github_setup {
                text.push_str(&format!("\n- {step}"));
            }
        }
        text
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
                    CheckStatus::NotChecked => "not checked".to_owned(),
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
        if self.strictness == Strictness::Strict {
            text.push_str(&unchecked_list(self));
        } else if self.unchecked > 0 {
            text.push_str(&format!("\n\n{} not checked:", self.unchecked));
            text.push_str(&unchecked_list(self));
        }
        for check in &self.checks {
            for note in &check.notes {
                text.push_str(&format!("\nnote, {}: {note}", check.name.as_str()));
            }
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

/// The items no check could look at, as a list.
fn unchecked_list(view: &ConfigCheckView) -> String {
    problem_list(view.checks.iter().flat_map(|check| {
        check.not_checked.iter().map(|message| Located {
            path: Path::new(check.name.as_str()),
            line: None,
            message,
        })
    }))
}

impl View for ConfigImportView {
    fn text(&self) -> String {
        let (written, edited) = match self.dry_run {
            DryRun::Off => ("written", "edited"),
            DryRun::On => ("would be written", "would be edited"),
        };
        let summary = &self.summary;
        let mut rows = vec![
            (
                "translated",
                format!(
                    "{} tasks, {} tools, {} variables",
                    summary.tasks_translated,
                    summary.tools_translated,
                    summary.variables_translated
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
                names::list(&summary.tools_missing_from_catalog),
            ));
        }
        let mut sections = vec![format!("{}\n{}", table::fields(rows), summary.closing)];

        let mut to_port = Table::new(["entry", "source", "reason"]);
        let entries = self
            .tools
            .iter()
            .map(|entry| {
                (
                    format!("tool {}", entry.tool),
                    &entry.source,
                    &entry.outcome,
                )
            })
            .chain(self.variables.iter().map(|entry| {
                (
                    format!("variable {}", entry.variable),
                    &entry.source,
                    &entry.outcome,
                )
            }))
            .chain(self.tasks.iter().map(|entry| {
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
        if !self.renames.is_empty() {
            let mut renames = Table::new(["renamed task", "address"]);
            for rename in &self.renames {
                renames.push([rename.task.clone(), rename.address.clone()]);
            }
            sections.push(renames.render());
        }
        if !self.files.is_empty() {
            let mut files = Table::new(["file", "outcome"]);
            for file in &self.files {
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
}
