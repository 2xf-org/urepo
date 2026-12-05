//! `build`: one image from `{context}`, pushed to its registry.

use std::path::{Path, PathBuf};

use serde_json::Value;
use urepo_api::path::join;
use urepo_api::{BuildAnswer, BuildQuestion, ExtensionError, RegistryLogin};
use urepo_sys::{Command, Input, Output, Sys, Variables};

use crate::{DOCKERFILE, IMAGE};

/// The program that builds and pushes the image.
const DOCKER: &str = "docker";

/// The variables that docker gets from urepo: where it finds its daemon
/// and its configuration, and no secret. The password of a login goes to it
/// on its standard input.
const DOCKER_VARIABLES: [&str; 8] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "DOCKER_HOST",
    "DOCKER_CONFIG",
    "DOCKER_CONTEXT",
    "DOCKER_CERT_PATH",
    "DOCKER_TLS_VERIFY",
];

/// The platform of Railway's machines.
const PLATFORM: &str = "linux/amd64";

/// Builds the image of the project, pushes it, and answers with the image at
/// its digest.
pub(crate) async fn build(
    sys: &dyn Sys,
    question: &BuildQuestion,
) -> Result<BuildAnswer, ExtensionError> {
    let project = &question.project;
    let image = match (project.settings.get(IMAGE), &question.registry) {
        (Some(image), _) => image.clone(),
        (None, Some(registry)) => {
            if let Some(login) = &question.registry_login {
                log_in(sys, question, login).await?;
            }
            registry.clone()
        }
        (None, None) => {
            return Err(ExtensionError::new(format!(
                "the forge gives no registry for the image of {name}\n  fix: add image = \"<registry>/<owner>/{name}\" to [project.{name}.deploy] in urepo.toml",
                name = project.name
            )));
        }
    };
    let dockerfile = question.context.join(join(
        &project.path,
        project
            .settings
            .get(DOCKERFILE)
            .map_or("Dockerfile", String::as_str),
    ));
    let tag = format!("{image}:{}", question.commit.as_str());
    let metadata = metadata_file(sys);
    let arguments = [
        "buildx",
        "build",
        "--platform",
        PLATFORM,
        "--file",
        &dockerfile.to_string_lossy(),
        "--tag",
        &tag,
        "--push",
        "--metadata-file",
        &metadata.to_string_lossy(),
        &question.context.to_string_lossy(),
    ]
    .map(str::to_owned);
    let built = docker(sys, &question.context, &arguments, Input::Closed).await;
    let read = sys.read(&metadata);
    let _ = sys.remove(&metadata);
    built.map_err(|output| {
        ExtensionError::new(format!(
            "docker could not build or push {tag}:\n{output}\n  fix: correct what docker reports, then deploy again"
        ))
    })?;
    let digest = read
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|metadata| {
            metadata
                .get("containerimage.digest")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|digest| digest.starts_with("sha256:"))
        .ok_or_else(|| {
            ExtensionError::new(format!(
                "docker pushed {tag}, and did not say which image it pushed\n  fix: use a docker with buildx 0.9 or newer, then deploy again"
            ))
        })?;
    Ok(BuildAnswer {
        keep: Vec::new(),
        image: Some(format!("{image}@{digest}")),
    })
}

/// Logs docker in to the registry of the forge, as `login` says, with the
/// password in its variable.
async fn log_in(
    sys: &dyn Sys,
    question: &BuildQuestion,
    login: &RegistryLogin,
) -> Result<(), ExtensionError> {
    let host = &login.host;
    let password = sys.variable(&login.password).ok_or_else(|| {
        ExtensionError::new(format!(
            "docker cannot log in to {host}, because {} is not set\n  fix: give the deploy job of the forge {}, then deploy again",
            login.password, login.password
        ))
    })?;
    let arguments =
        ["login", host, "--username", &login.user, "--password-stdin"].map(str::to_owned);
    docker(
        sys,
        &question.context,
        &arguments,
        Input::Bytes(password.into_bytes()),
    )
    .await
    .map_err(|output| {
        ExtensionError::new(format!(
            "docker could not log in to {host}:\n{output}\n  fix: give the deploy job of the forge the right to write packages, then deploy again"
        ))
    })
}

/// A new path for the file where docker says what it pushed.
fn metadata_file(sys: &dyn Sys) -> PathBuf {
    let folder = sys
        .variable("TMPDIR")
        .filter(|folder| !folder.is_empty())
        .unwrap_or_else(|| "/tmp".to_owned());
    Path::new(&folder).join(format!("urepo-image-{:016x}.json", sys.random()))
}

/// Runs docker with `arguments` in `folder`, and answers with its output
/// when it fails.
async fn docker(
    sys: &dyn Sys,
    folder: &Path,
    arguments: &[String],
    input: Input,
) -> Result<(), String> {
    let command = Command {
        program: DOCKER.to_owned(),
        arguments: arguments.to_vec(),
        folder: folder.to_path_buf(),
        variables: Variables::only(sys, &DOCKER_VARIABLES).into(),
        input,
        output: Output::Captured,
    };
    let mut child = sys.spawn(command).map_err(|error| error.to_string())?;
    let finished = child.finish().await.map_err(|error| error.to_string())?;
    if finished.exit.success() {
        return Ok(());
    }
    let output = String::from_utf8_lossy(&finished.interleaved())
        .trim()
        .to_owned();
    if output.is_empty() {
        return Err(format!("docker {}", finished.exit));
    }
    Err(output)
}
