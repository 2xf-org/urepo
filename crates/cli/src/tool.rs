//! The `tool` group: the tools of the workspace and the projects that use them.

use clap::{Args, Subcommand, ValueEnum};
use urepo_core::model::Project;
use urepo_core::tool;
use urepo_core::tool::{
    InstallOutcome, LockOutcome, Shell, ToolInstallView, ToolListView, ToolLockView, ToolShellView,
    UrepoPin, UrepoPinOutcome,
};

use crate::context::Context;
use crate::exit::Exit;
use crate::table::Table;
use crate::view::{Report, View};

/// The arguments of `urepo tool`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The commands of the `tool` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// List the version of each tool that each project resolves.
    List,
    /// Download, check and unpack the tools of every project.
    Install,
    /// Lock the archive of every tool for every platform, without installing it.
    Lock,
    /// Run a program with the tools of the project of the current folder first on the path.
    Run {
        /// The program and its arguments, after `--`.
        #[arg(last = true, required = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Print the lines that put the tools of the current project on the path of a shell.
    Shell {
        /// The syntax of the lines; the platform's usual shell by default.
        #[arg(long, value_enum)]
        shell: Option<ShellName>,
    },
}

/// The shells `urepo tool shell` writes for.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum ShellName {
    /// `sh`, `bash` and `zsh`.
    Posix,
    /// `fish`.
    Fish,
    /// PowerShell.
    Powershell,
}

impl From<ShellName> for Shell {
    fn from(name: ShellName) -> Self {
        match name {
            ShellName::Posix => Self::Posix,
            ShellName::Fish => Self::Fish,
            ShellName::Powershell => Self::PowerShell,
        }
    }
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let graph = context.graph().await?;
    let sys = context.sys();
    match arguments.action {
        Action::List => {
            let projects: Vec<&Project> = graph.projects().collect();
            context.report(&tool::list(graph.workspace(), &projects))
        }
        Action::Install => {
            let projects: Vec<&Project> = graph.projects().collect();
            let catalog = context.session().tool_catalog()?;
            let view = tool::install(
                sys,
                graph.workspace(),
                &projects,
                catalog,
                context.dry_run(),
            )
            .await?;
            context.report(&view)
        }
        Action::Lock => {
            let projects: Vec<&Project> = graph.projects().collect();
            let catalog = context.session().tool_catalog()?;
            let view = tool::lock(
                sys,
                graph.workspace(),
                &projects,
                catalog,
                context.dry_run(),
            )
            .await?;
            context.report(&view)
        }
        Action::Run { command } => {
            let project = graph.tools_owner(context.folder())?;
            let toolbox = context.session().toolbox()?;
            let (program, arguments) = command
                .split_first()
                .expect("clap requires at least the program");
            let ended = toolbox
                .run(sys, &project, context.folder(), program, arguments)
                .await?;
            Ok(Report {
                body: String::new(),
                exit: Exit::of_program(ended),
                silent: true,
            })
        }
        Action::Shell { shell } => {
            let project = graph.tools_owner(context.folder())?;
            let toolbox = context.session().toolbox()?;
            let shell = shell.map_or_else(|| Shell::default_for(sys.platform()), Shell::from);
            let view = tool::shell(sys, toolbox, &project, shell)?;
            context.report(&view)
        }
    }
}

impl View for ToolListView {
    fn text(&self) -> String {
        if let Some(empty) = &self.empty {
            return empty.clone();
        }
        let mut sections = Vec::new();
        if !self.root.is_empty() {
            let mut table = Table::new(["tool", "version"]);
            for tool in &self.root {
                table.push([tool.tool.to_string(), tool.version.to_string()]);
            }
            sections.push(table.render());
        }
        let mut table = Table::new(["project", "tool", "version", "root"]);
        for project in &self.projects {
            for tool in &project.tools {
                let root = match (&tool.root, tool.differs) {
                    (_, false) => String::new(),
                    (Some(version), true) => version.to_string(),
                    (None, true) => "none".to_owned(),
                };
                table.push([
                    project.project.to_string(),
                    tool.tool.to_string(),
                    tool.version.to_string(),
                    root,
                ]);
            }
        }
        if !table.is_empty() {
            sections.push(table.render());
        }
        sections.join("\n\n")
    }
}

impl View for ToolInstallView {
    fn text(&self) -> String {
        let tools = match &self.empty {
            Some(empty) => empty.clone(),
            None => tools_table(self),
        };
        with_pin(self.urepo.as_ref(), tools)
    }
}

impl View for ToolLockView {
    fn text(&self) -> String {
        let tools = match &self.empty {
            Some(empty) => empty.clone(),
            None => {
                let mut table = Table::new(["tool", "version", "platform", "outcome", "url"]);
                for entry in &self.tools {
                    let outcome = match entry.outcome {
                        LockOutcome::Locked => "locked",
                        LockOutcome::AlreadyLocked => "already locked",
                        LockOutcome::WouldLock => "would lock",
                        LockOutcome::Dropped => "dropped",
                        LockOutcome::WouldDrop => "would drop",
                    };
                    table.push([
                        entry.tool.to_string(),
                        entry.version.to_string(),
                        entry.platform.clone(),
                        outcome.to_owned(),
                        entry.url.clone(),
                    ]);
                }
                table.render()
            }
        };
        with_pin(self.urepo.as_ref(), tools)
    }
}

/// `tools` under a line that says what happened to the pin of `urepo`, when
/// the workspace has the `urepo` script.
fn with_pin(pin: Option<&UrepoPin>, tools: String) -> String {
    let Some(pin) = pin else {
        return tools;
    };
    let outcome = match pin.outcome {
        UrepoPinOutcome::Recorded => "pinned",
        UrepoPinOutcome::AlreadyRecorded => "already pinned",
        UrepoPinOutcome::WouldRecord => "would pin",
    };
    if pin.platforms.is_empty() {
        format!("urepo {}  {outcome}\n\n{tools}", pin.version)
    } else {
        format!(
            "urepo {}  {outcome} for {}\n\n{tools}",
            pin.version,
            pin.platforms.join(", ")
        )
    }
}

/// One row for each tool of `view`, with what happened to it.
fn tools_table(view: &ToolInstallView) -> String {
    let mut table = Table::new(["tool", "version", "outcome", "url"]);
    for tool in &view.tools {
        let outcome = match tool.outcome {
            InstallOutcome::Installed => "installed",
            InstallOutcome::AlreadyInstalled => "already installed",
            InstallOutcome::WouldInstall => "would install",
            InstallOutcome::WouldResolve => "would resolve",
        };
        table.push([
            tool.tool.to_string(),
            tool.version.to_string(),
            outcome.to_owned(),
            tool.url.clone(),
        ]);
    }
    table.render()
}

/// The lines to evaluate, one on each line of text, so that
/// `eval "$(urepo tool shell)"` works; a project without tools prints a comment,
/// which every shell `urepo tool shell` writes for ignores.
impl View for ToolShellView {
    fn text(&self) -> String {
        match &self.empty {
            Some(empty) => format!("# {empty}"),
            None => self.lines.join("\n"),
        }
    }
}
