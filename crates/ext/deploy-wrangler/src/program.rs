//! The `wrangler` program of a project, and the commands that urepo gives it.

use std::path::{Path, PathBuf};

use urepo_api::{ExtensionError, RunQuestion};
use urepo_sys::{Command, Error, Input, Output, Sys, Variables};

/// The variables of the caller that `wrangler` gets beside its own: the ones
/// that a Node program needs to find its tools, its home, and its proxy.
const NEEDED: [&str; 16] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "TERM",
    "XDG_CONFIG_HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
];

/// The starts of the names of the variables that `wrangler` reads, such as
/// `CLOUDFLARE_API_TOKEN`. A deploy job holds only the secrets of its own
/// environment, so these are the secrets of that environment.
const OWN: [&str; 2] = ["CLOUDFLARE_", "WRANGLER_"];

/// Runs `wrangler deploy` of the kept files of `question` to the Worker of
/// its environment, in the folder of the project, with `extra` arguments
/// after the others.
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
    kept: &str,
    extra: &[&str],
) -> Result<String, ExtensionError> {
    let folder = question.root.join(&question.project.path);
    let program = program(sys, &question.root, &folder);
    let assets = question.files.join(kept).to_string_lossy().into_owned();
    let message = format!("urepo deploys {}", question.build.commit.short());
    let mut arguments = vec![
        "deploy",
        "--env",
        &question.environment,
        "--assets",
        &assets,
        "--message",
        &message,
    ];
    arguments.extend_from_slice(extra);
    let command = Command {
        program: program.to_string_lossy().into_owned(),
        arguments: arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect(),
        folder,
        variables: variables(sys).into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let shown = format!("wrangler {}", arguments[..3].join(" "));
    let mut child = sys.spawn(command).map_err(|error| match error {
        Error::Process { .. } if program == Path::new("wrangler") => ExtensionError::new(format!(
            "{shown} cannot start: {error}\n  fix: add wrangler to the devDependencies of {}/package.json",
            question.project.path
        )),
        error => ExtensionError::new(error.to_string()),
    })?;
    let finished = child
        .finish()
        .await
        .map_err(|error| ExtensionError::new(error.to_string()))?;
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

/// The `wrangler` that npm installed for the project in `folder`, in it or
/// in a folder above it up to `root`, or else `wrangler` from `PATH`.
fn program(sys: &dyn Sys, root: &Path, folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .take_while(|above| above.starts_with(root))
        .map(|above| above.join("node_modules").join(".bin").join("wrangler"))
        .find(|installed| sys.metadata(installed).is_ok_and(|found| found.is_some()))
        .unwrap_or_else(|| PathBuf::from("wrangler"))
}

/// The variables of `wrangler`: [`NEEDED`], and each variable of the caller
/// whose name starts with one of [`OWN`]. No other secret of the caller
/// reaches it.
fn variables(sys: &dyn Sys) -> Variables {
    sys.variables()
        .into_iter()
        .filter(|(name, _)| OWN.iter().any(|start| name.starts_with(start)))
        .fold(Variables::only(sys, &NEEDED), |variables, (name, value)| {
            variables.with(name, value)
        })
}
