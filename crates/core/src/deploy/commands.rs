//! A deploy extension made of the commands of the file: `build`, `keep`,
//! `run`, and `verify` of `[project.<name>.deploy]` or of `[deploy.<name>]`.
//!
//! Each command runs with `sh`, with `PATH`, `HOME`, `TMPDIR`, `LANG`,
//! `TERM`, and the variables that `secrets` names, and with `{project}`,
//! `{environment}`, `{commit}`, `{from}`, and `{context}` filled in. `build`
//! runs at the root of the repository at the commit of the build. `run` and
//! `verify` run in the folder of the build: the repository at the commit of
//! the build, with the kept files where `build` made them.

use std::path::Path;

use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, DeployCommands, ExtensionError, RunAnswer, RunQuestion,
    Tasks,
};
use urepo_sys::{BoxFuture, Command, Sys, Variables};

/// How many lines of the end of the output of a command that fails urepo
/// shows.
const TAIL: usize = 20;

/// The variables of the shell that every command gets.
const SHELL: [&str; 5] = ["PATH", "HOME", "TMPDIR", "LANG", "TERM"];

/// The deploy commands of one project.
pub(crate) struct Commands<'commands> {
    /// The name that the project gives, such as `fly`, or the name of the
    /// project for its own commands.
    name: String,
    /// The commands.
    commands: &'commands DeployCommands,
    /// The variables of the shell that they get.
    secrets: Vec<String>,
}

impl<'commands> Commands<'commands> {
    /// The commands `commands`, which `name` names, with the variables that
    /// `secrets` names.
    pub(crate) fn new(
        name: &str,
        commands: &'commands DeployCommands,
        secrets: Vec<String>,
    ) -> Self {
        Self {
            name: name.to_owned(),
            commands,
            secrets,
        }
    }

    /// Whether a `build` command names `{environment}`, so each environment
    /// gets a build of its own.
    pub(crate) fn per_environment(commands: &DeployCommands) -> bool {
        commands
            .build
            .iter()
            .any(|command| command.contains("{environment}"))
    }
}

/// The words that a command of the file can name, and their values.
struct Fill<'fill> {
    project: &'fill str,
    environment: Option<&'fill str>,
    commit: &'fill str,
    from: Option<&'fill str>,
    context: &'fill Path,
}

impl Fill<'_> {
    /// `text` with each word filled in.
    fn fill(&self, text: &str) -> String {
        text.replace("{project}", self.project)
            .replace("{environment}", self.environment.unwrap_or_default())
            .replace("{commit}", self.commit)
            .replace("{from}", self.from.unwrap_or_default())
            .replace("{context}", &quoted(&self.context.to_string_lossy()))
    }
}

/// `text` as one word of `sh`, in single quotes.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

impl Deploy for Commands<'_> {
    fn name(&self) -> &str {
        &self.name
    }

    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        _tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async move {
            let fill = Fill {
                project: &question.project.name,
                environment: question.environment.as_deref(),
                commit: question.commit.as_str(),
                from: None,
                context: &question.context,
            };
            run_all(
                sys,
                &question.root,
                &fill,
                &self.commands.build,
                &self.secrets,
            )
            .await?;
            Ok(BuildAnswer {
                keep: self
                    .commands
                    .keep
                    .iter()
                    .map(|kept| fill.fill(kept))
                    .collect(),
                image: None,
            })
        })
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            run_all(
                sys,
                &question.root,
                &run_fill(question),
                &self.commands.run,
                &self.secrets,
            )
            .await?;
            Ok(RunAnswer {})
        })
    }

    fn verify<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(verify(sys, question, &self.commands.verify, &self.secrets))
    }
}

/// Runs each of `verify` for `question`, with the variables that `secrets`
/// names: the `verify` of the file that follows the `run` and the `verify`
/// of any deploy extension.
///
/// # Errors
///
/// When a command fails, with the end of its output.
pub(crate) async fn verify(
    sys: &dyn Sys,
    question: &RunQuestion,
    verify: &[String],
    secrets: &[String],
) -> Result<RunAnswer, ExtensionError> {
    run_all(sys, &question.root, &run_fill(question), verify, secrets).await?;
    Ok(RunAnswer {})
}

/// The words of a command of `run` or `verify`.
fn run_fill(question: &RunQuestion) -> Fill<'_> {
    Fill {
        project: &question.project.name,
        environment: Some(&question.environment),
        commit: question.build.commit.as_str(),
        from: question.from.as_ref().map(|from| from.as_str()),
        context: &question.context,
    }
}

/// Runs each of `commands`, filled in, at `root`, one after the other, with
/// the variables that `secrets` names, and stops at the first that fails.
async fn run_all(
    sys: &dyn Sys,
    root: &Path,
    fill: &Fill<'_>,
    commands: &[String],
    secrets: &[String],
) -> Result<(), ExtensionError> {
    let secrets: Vec<&str> = secrets.iter().map(String::as_str).collect();
    for command in commands {
        let script = fill.fill(command);
        let mut shell = Command::shell(&script, root.to_path_buf());
        shell.variables = Variables::only(sys, &SHELL)
            .with_caller(sys, &secrets)
            .into();
        let mut child = sys.spawn(shell).map_err(|error| {
            ExtensionError::new(format!(
                "{script} cannot start: {error}\n  fix: install the program that {script} names"
            ))
        })?;
        let finished = child.finish().await.map_err(|error| {
            ExtensionError::new(format!(
                "{script} stopped: {error}\n  fix: run {script} again"
            ))
        })?;
        if !finished.exit.success() {
            let output = String::from_utf8_lossy(&finished.interleaved()).into_owned();
            let lines: Vec<&str> = output
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            let tail = lines[lines.len().saturating_sub(TAIL)..].join("\n");
            return Err(ExtensionError::new(format!(
                "{script} {}:\n{tail}\n  fix: correct what {script} reports",
                finished.exit
            )));
        }
    }
    Ok(())
}
