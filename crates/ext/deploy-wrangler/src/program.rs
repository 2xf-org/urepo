//! The `wrangler` program of a project, and the commands that urepo gives it.

use std::path::{Path, PathBuf};

use urepo_api::{ExtensionError, RunQuestion};
use urepo_sys::{Command, Error, Input, Output, Sys, Variables};

/// The variables of the caller that `wrangler` gets beside its secrets: the
/// ones it needs to find Node and its home.
const NEEDED: [&str; 2] = ["PATH", "HOME"];

/// The secrets of the environment that `wrangler` reads. A token of the
/// Cloudflare API, and the account when the wrangler config does not name it.
pub(crate) const SECRETS: [&str; 2] = ["CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID"];

/// Runs `wrangler deploy` of the build of `question` to the Worker of its
/// environment, in the folder of the project in `{context}`, which holds
/// the project at the commit of the build, with the folder `assets` below
/// the folder of the project when the config names one, and with `extra`
/// arguments after the others.
///
/// It answers with what `wrangler` printed.
///
/// # Errors
///
/// When `wrangler` cannot start, or when it fails. The error holds what it
/// printed.
pub(crate) async fn deploy(
    sys: &dyn Sys,
    question: &RunQuestion,
    assets: Option<&str>,
    extra: &[&str],
) -> Result<String, ExtensionError> {
    let folder = question.context.join(&question.project.path);
    let program = program(sys, question);
    let assets = assets.map(|assets| {
        question
            .files
            .join(&question.project.path)
            .join(assets)
            .to_string_lossy()
            .into_owned()
    });
    let message = format!("urepo deploys {}", question.build.commit.short());
    let mut arguments = vec!["deploy", "--env", &question.environment];
    if let Some(assets) = &assets {
        arguments.extend(["--assets", assets.as_str()]);
    }
    arguments.extend(["--message", &message]);
    arguments.extend_from_slice(extra);
    let command = Command {
        program: program.to_string_lossy().into_owned(),
        arguments: arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect(),
        folder,
        variables: variables(sys, question).into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let shown = format!("wrangler {}", arguments[..3].join(" "));
    let mut child = sys.spawn(command).map_err(|error| match error {
        Error::Process { .. } if program == Path::new("wrangler") => ExtensionError::new(format!(
            "{shown} cannot start: {error}\n  fix: add wrangler to the devDependencies of {}/package.json",
            question.project.path
        )),
        error => ExtensionError::new(format!(
            "{shown} cannot start: {error}\n  fix: npm install in {}, then deploy again",
            question.project.path
        )),
    })?;
    let finished = child.finish().await.map_err(|error| {
        ExtensionError::new(format!(
            "{shown} stopped before it ended: {error}\n  fix: urepo deploy {}@{} again",
            question.project.name, question.environment
        ))
    })?;
    let printed = String::from_utf8_lossy(&finished.interleaved())
        .trim()
        .to_owned();
    if finished.exit.success() {
        return Ok(printed);
    }
    Err(ExtensionError::new(format!(
        "{shown} {}:\n{printed}\n  fix: correct what wrangler reports, then deploy again",
        finished.exit
    )))
}

/// The `wrangler` that npm installed for the project of `question`: in
/// `node_modules/.bin` of its folder or of a folder above it, in the folder
/// of the build, or else `wrangler` from `PATH`.
fn program(sys: &dyn Sys, question: &RunQuestion) -> PathBuf {
    let base = &question.context;
    base.join(&question.project.path)
        .ancestors()
        .take_while(|above| above.starts_with(base))
        .map(|above| above.join("node_modules").join(".bin").join("wrangler"))
        .find(|installed| sys.metadata(installed).is_ok_and(|found| found.is_some()))
        .unwrap_or_else(|| PathBuf::from("wrangler"))
}

/// The variables of `wrangler`: [`NEEDED`], [`SECRETS`], and the secrets
/// that the deploy table of the project names, and no other variable of the
/// caller.
fn variables(sys: &dyn Sys, question: &RunQuestion) -> Variables {
    let mut secrets: Vec<&str> = SECRETS.to_vec();
    secrets.extend(question.project.secrets.iter().map(String::as_str));
    Variables::only(sys, &NEEDED).with_caller(sys, &secrets)
}
