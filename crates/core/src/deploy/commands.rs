//! A deploy extension made of the commands of the file: `build`, `keep`,
//! `run`, and `verify` of `[project.<name>.deploy]` or of `[deploy.<name>]`.
//!
//! Each command runs with `sh` at the root of the repository, with `PATH`,
//! `HOME`, `TMPDIR`, `LANG`, `TERM`, and the variables that `secrets` names,
//! and with `{project}`, `{environment}`, `{commit}`,
//! `{from}`, and `{context}` filled in. `run` finds the kept files of the
//! build where `build` made them: urepo puts them back first.

use std::path::{Path, PathBuf};

use urepo_api::{
    BuildAnswer, BuildQuestion, Deploy, DeployCommands, ExtensionError, RunAnswer, RunQuestion,
    Tasks,
};
use urepo_sys::{BoxFuture, Command, Found, Put, Sys, Variables};

use crate::files;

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
            .replace("{context}", &self.context.to_string_lossy())
    }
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
            put_back(sys, &question.files, &question.root, &question.build.keep)?;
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

/// Puts the kept files of a build, in `files`, back at their paths below
/// `root`. A file goes only where nothing is, or where the same file is, so
/// urepo changes no file that it did not write.
fn put_back(
    sys: &dyn Sys,
    files: &Path,
    root: &Path,
    keep: &[String],
) -> Result<(), ExtensionError> {
    for kept in keep {
        for file in files::below(sys, &files.join(kept)).map_err(machine)? {
            let relative: PathBuf = if file.as_os_str().is_empty() {
                PathBuf::from(kept)
            } else {
                Path::new(kept).join(file)
            };
            let wanted = content(sys, files, &relative).map_err(machine)?;
            let there = content(sys, root, &relative).map_err(machine)?;
            if there.is_some() && there == wanted {
                continue;
            }
            if there.is_some() {
                return Err(ExtensionError::new(format!(
                    "{} is not the file that the build kept, and urepo does not write over it\n  fix: remove {}",
                    relative.display(),
                    relative.display()
                )));
            }
            let from = files.join(&relative);
            let put = match &wanted {
                Some((Found::File { mode }, _)) => Put::File {
                    from: &from,
                    mode: *mode,
                },
                Some((Found::Link { target }, _)) => Put::Link { target },
                Some((Found::Folder { .. } | Found::Other, _)) | None => continue,
            };
            sys.put_below(root, &relative, put).map_err(machine)?;
        }
    }
    Ok(())
}

/// What is at `path` below `base`, with the hash of the bytes of a file.
fn content(
    sys: &dyn Sys,
    base: &Path,
    path: &Path,
) -> urepo_sys::Result<Option<(Found, Option<String>)>> {
    let Some(found) = sys.look_below(base, path)? else {
        return Ok(None);
    };
    let hash = match found {
        Found::File { .. } => {
            let mut bytes = Vec::new();
            sys.read_below(base, path, &mut |piece| bytes.extend_from_slice(piece))?;
            Some(crate::hash::bytes(&bytes))
        }
        _ => None,
    };
    Ok(Some((found, hash)))
}

/// A file that cannot be read or written.
fn machine(error: urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "{error}\n  fix: give urepo the right to write the repository and ~/.urepo/cache"
    ))
}
