//! The `tool` group: the tools of the workspace and the projects that use them.

use clap::{Args, Subcommand, ValueEnum};
use urepo_old_core::model::Project;
use urepo_old_core::tool;
use urepo_old_core::tool::{
    HookShell, InstallOutcome, LockOutcome, Shell, ToolActivateView, ToolInstallView, ToolListView,
    ToolLockView, ToolShellView,
};

use crate::context::Context;
use crate::exit::Exit;
use crate::flags::DryRunFlag;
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
    /// Lock the archive and checksum of every tool for every platform.
    Lock {
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
    /// Print the lines that put the tools of the current project on the path of a shell.
    Shell {
        /// The syntax of the lines; the platform's usual shell by default.
        #[arg(long, value_enum)]
        shell: Option<ShellName>,
    },
    /// Refused with the name of `urepo install`.
    #[command(hide = true)]
    Install {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },
    /// Refused with the name of `urepo exec`.
    #[command(hide = true)]
    Run {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },
}

impl Arguments {
    /// Where a command that left the group went, as the refusal says it.
    pub(crate) fn moved(&self) -> Option<&'static str> {
        match self.action {
            Action::Install { .. } => Some("`urepo tool install` moved to `urepo install`"),
            Action::Run { .. } => Some("`urepo tool run` moved to `urepo exec`"),
            Action::List | Action::Lock { .. } | Action::Shell { .. } => None,
        }
    }
}

/// The arguments of `urepo exec`.
#[derive(Args, Debug)]
pub(crate) struct ExecArguments {
    /// The program and its arguments, as you would type them; put `--` first
    /// when the program's own flags could be read as urepo's.
    #[arg(
        trailing_var_arg = true,
        allow_hyphen_values = true,
        required = true,
        value_name = "COMMAND"
    )]
    command: Vec<String>,
}

/// The arguments of `urepo install`.
#[derive(Args, Debug)]
pub(crate) struct InstallArguments {
    #[command(flatten)]
    dry_run: DryRunFlag,
}

/// The arguments of `urepo activate`.
#[derive(Args, Debug)]
pub(crate) struct ActivateArguments {
    /// The shell whose profile evaluates the hook.
    #[arg(value_enum)]
    shell: HookShellName,
}

/// The shells `urepo activate` writes a hook for.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum HookShellName {
    /// `zsh`: `eval "$(urepo activate zsh)"` in `~/.zshrc`.
    Zsh,
    /// `bash`: `eval "$(urepo activate bash)"` in `~/.bashrc`.
    Bash,
    /// `fish`: `urepo activate fish | source` in `~/.config/fish/config.fish`.
    Fish,
}

impl From<HookShellName> for HookShell {
    fn from(name: HookShellName) -> Self {
        match name {
            HookShellName::Zsh => Self::Zsh,
            HookShellName::Bash => Self::Bash,
            HookShellName::Fish => Self::Fish,
        }
    }
}

/// Runs the program of `arguments` in the current folder with the tools of
/// its project first on the path, and exits as the program did.
pub(crate) async fn exec(
    arguments: ExecArguments,
    context: &Context<'_>,
) -> anyhow::Result<Report> {
    let graph = context.graph().await?;
    let sys = context.sys();
    let project = graph.tools_owner(context.folder())?;
    let toolbox = context.session().toolbox()?;
    toolbox.install(sys, &project).await?;
    let (program, rest) = arguments
        .command
        .split_first()
        .expect("clap requires at least the program");
    let ended = toolbox
        .run(sys, &project, context.folder(), program, rest)
        .await?;
    Ok(Report {
        body: String::new(),
        exit: Exit::of_program(ended),
        silent: true,
    })
}

/// Installs every locked tool of every project.
pub(crate) async fn install(
    arguments: InstallArguments,
    context: &Context<'_>,
) -> anyhow::Result<Report> {
    let graph = context.graph().await?;
    let projects: Vec<&Project> = graph.projects().collect();
    let view = tool::install(
        context.sys(),
        graph.workspace(),
        &projects,
        arguments.dry_run.get(),
    )
    .await?;
    context.report(&view)
}

/// Prints the hook for the named shell; it needs no workspace.
pub(crate) fn activate(
    arguments: &ActivateArguments,
    context: &Context<'_>,
) -> anyhow::Result<Report> {
    context.report(&tool::activate(arguments.shell.into()))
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
    if matches!(arguments.action, Action::Lock { .. }) {
        context.session().configuration_to_replace_lock()?;
    }
    let graph = context.graph().await?;
    let sys = context.sys();
    match arguments.action {
        Action::List => {
            let projects: Vec<&Project> = graph.projects().collect();
            context.report(&tool::list(graph.workspace(), &projects))
        }
        Action::Lock { dry_run } => {
            let projects: Vec<&Project> = graph.projects().collect();
            let catalog = context.session().tool_catalog()?;
            let view =
                tool::lock(sys, graph.workspace(), &projects, catalog, dry_run.get()).await?;
            context.report(&view)
        }
        Action::Shell { shell } => {
            let project = graph.tools_owner(context.folder())?;
            let toolbox = context.session().toolbox()?;
            toolbox.install(sys, &project).await?;
            let shell = shell.map_or_else(|| Shell::default_for(sys.platform()), Shell::from);
            let view = tool::shell(sys, toolbox, &project, shell)?;
            context.report(&view)
        }
        Action::Install { .. } | Action::Run { .. } => {
            unreachable!("`main` refuses a moved command before it runs")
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
        match &self.empty {
            Some(empty) => empty.clone(),
            None => tools_table(self),
        }
    }
}

impl View for ToolLockView {
    fn text(&self) -> String {
        match &self.empty {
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
        }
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

/// The hook, as the shell's profile evaluates it.
impl View for ToolActivateView {
    fn text(&self) -> String {
        self.script.clone()
    }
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
