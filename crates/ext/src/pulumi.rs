//! The built-in `pulumi` extension, a deployer: a release table names it with
//! `use = "pulumi"` to release a Pulumi project with the `pulumi` command.
//!
//! The project's folder holds `Pulumi.yaml`, and the stack of an environment
//! has the environment's name. Every command runs in the project's folder of
//! the request's checkout, without prompts, with the caller's environment,
//! which names the backend (`PULUMI_BACKEND_URL`) and holds the secrets
//! passphrase or key. The core puts the project's tools first on its `PATH`.
//!
//! - `current`: the commit the stack's `urepo:commit` tag names, or none when
//!   the stack or the tag does not exist.
//! - `plan`: `pulumi preview --refresh`, one step per resource it would
//!   change, so a change made outside Pulumi shows as a step too.
//! - `apply`: `pulumi up --refresh`, then the tag set to the commit.
//!
//! Before `plan` and `apply`, `pulumi install` installs the program's
//! dependencies and plugins, and `pulumi stack select --create` makes the
//! stack the first time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use urepo_core::extension::{
    ApplyAnswer, ApplyRequest, CurrentAnswer, CurrentRequest, Extension, ExtensionError,
    MessageVersion, PlanAnswer, PlanRequest, Question, Reply, Step,
};
use urepo_core::model::{Commit, ExtensionName};
use urepo_sys::{Command, Input, Output, Sys, Variables};

use crate::asking::{self, Asking};

/// The stack tag that names the commit a stack was last released at.
const TAG: &str = "urepo:commit";

/// Releases Pulumi projects.
pub struct Pulumi {
    name: ExtensionName,
}

impl Pulumi {
    /// The extension.
    #[must_use]
    pub fn new() -> Self {
        Self {
            name: asking::name("pulumi"),
        }
    }

    /// Runs `pulumi` with `arguments` in `folder`, and the standard output
    /// when it succeeds.
    async fn pulumi(
        &self,
        asking: &Asking<'_>,
        folder: &Path,
        arguments: &[&str],
    ) -> Result<Vec<u8>, ExtensionError> {
        let mut words = arguments
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        words.push("--non-interactive".to_owned());
        let mut variables: BTreeMap<String, String> = Variables::all(asking.sys).into();
        variables.insert("PULUMI_SKIP_UPDATE_CHECK".to_owned(), "true".to_owned());
        let command = Command {
            program: "pulumi".to_owned(),
            arguments: words,
            folder: folder.to_path_buf(),
            variables,
            input: Input::Closed,
            output: Output::Captured,
        };
        let answered = asking.run(command).await?;
        match answered.failure {
            Some(failure) => Err(asking.failed(format!(
                "`pulumi {}` failed: {failure}",
                arguments.join(" ")
            ))),
            None => Ok(answered.stdout),
        }
    }

    /// Installs the program's dependencies and selects the stack, creating it
    /// the first time.
    async fn prepare(
        &self,
        asking: &Asking<'_>,
        folder: &Path,
        stack: &str,
    ) -> Result<(), ExtensionError> {
        self.pulumi(asking, folder, &["install"]).await?;
        self.pulumi(asking, folder, &["stack", "select", stack, "--create"])
            .await?;
        Ok(())
    }

    fn asking<'call>(
        &'call self,
        sys: &'call dyn Sys,
        question: Question,
        root: &'call Path,
    ) -> Asking<'call> {
        Asking {
            extension: &self.name,
            question,
            sys,
            root,
        }
    }
}

impl Default for Pulumi {
    fn default() -> Self {
        Self::new()
    }
}

/// The project's folder in the checkout at `root`.
fn folder(root: &str, path: &str) -> PathBuf {
    let root = PathBuf::from(root);
    if path == "." { root } else { root.join(path) }
}

/// One stack of `pulumi stack ls --json`.
#[derive(Deserialize)]
struct Listed {
    name: String,
}

/// The output of `pulumi preview --json`, of which only the steps matter.
#[derive(Deserialize)]
struct Preview {
    #[serde(default)]
    steps: Vec<PreviewStep>,
}

/// One step of a preview: what it does, and the resource's URN.
#[derive(Deserialize)]
struct PreviewStep {
    op: String,
    urn: String,
}

/// The type of the resource that stands for the stack itself, which changes
/// with the program's outputs and deploys nothing.
const STACK: &str = "pulumi:pulumi:Stack";

/// The plan step of one preview step, or `None` for a resource that stays as
/// it is and for the stack itself. A URN ends with `::<type>::<name>`.
fn step(preview: &PreviewStep) -> Option<Step> {
    if matches!(preview.op.as_str(), "same" | "read") {
        return None;
    }
    let mut parts = preview.urn.rsplitn(3, "::");
    let name = parts.next().unwrap_or_default().to_owned();
    let what = parts.next().unwrap_or_default().to_owned();
    if what == STACK {
        return None;
    }
    let undo = match preview.op.as_str() {
        "create" | "import" => "delete it",
        "delete" | "discard" => "create it again",
        "update" | "refresh" => "restore the previous values",
        _ => "replace it again",
    };
    Some(Step {
        on: name,
        action: preview.op.clone(),
        what,
        undo: undo.to_owned(),
    })
}

impl Extension for Pulumi {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }

    fn current<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call CurrentRequest,
    ) -> Reply<'call, CurrentAnswer> {
        Box::pin(async move {
            let root = PathBuf::from(&request.root);
            let asking = self.asking(sys, Question::Current, &root);
            let folder = folder(&request.root, &request.path);
            let stack = request.environment.as_str();
            let listed = self
                .pulumi(&asking, &folder, &["stack", "ls", "--json"])
                .await?;
            let stacks: Vec<Listed> =
                serde_json::from_slice(&listed).map_err(|error| asking.malformed(error))?;
            if !stacks.iter().any(|listed| listed.name == stack) {
                return Ok(Some(CurrentAnswer {
                    v: MessageVersion,
                    commit: None,
                }));
            }
            let tags = self
                .pulumi(
                    &asking,
                    &folder,
                    &["stack", "tag", "ls", "--stack", stack, "--json"],
                )
                .await?;
            let tags: BTreeMap<String, String> =
                serde_json::from_slice(&tags).map_err(|error| asking.malformed(error))?;
            let commit = match tags.get(TAG) {
                Some(text) => Some(text.parse::<Commit>().map_err(|error| {
                    asking.malformed(format!("the tag {TAG} holds `{text}`: {error}"))
                })?),
                None => None,
            };
            Ok(Some(CurrentAnswer {
                v: MessageVersion,
                commit,
            }))
        })
    }

    fn plan<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call PlanRequest,
    ) -> Reply<'call, PlanAnswer> {
        Box::pin(async move {
            let root = PathBuf::from(&request.root);
            let asking = self.asking(sys, Question::Plan, &root);
            let folder = folder(&request.root, &request.path);
            let stack = request.environment.as_str();
            self.prepare(&asking, &folder, stack).await?;
            let printed = self
                .pulumi(
                    &asking,
                    &folder,
                    &["preview", "--stack", stack, "--refresh", "--json"],
                )
                .await?;
            let preview: Preview =
                serde_json::from_slice(&printed).map_err(|error| asking.malformed(error))?;
            Ok(Some(PlanAnswer {
                v: MessageVersion,
                steps: preview.steps.iter().filter_map(step).collect(),
            }))
        })
    }

    fn apply<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call ApplyRequest,
    ) -> Reply<'call, ApplyAnswer> {
        Box::pin(async move {
            let root = PathBuf::from(&request.root);
            let asking = self.asking(sys, Question::Apply, &root);
            let folder = folder(&request.root, &request.path);
            let stack = request.environment.as_str();
            let commit = request.commit.as_str();
            self.prepare(&asking, &folder, stack).await?;
            let message = format!("urepo releases {commit}");
            self.pulumi(
                &asking,
                &folder,
                &[
                    "up",
                    "--stack",
                    stack,
                    "--refresh",
                    "--yes",
                    "--skip-preview",
                    "--message",
                    &message,
                ],
            )
            .await?;
            self.pulumi(
                &asking,
                &folder,
                &["stack", "tag", "set", TAG, commit, "--stack", stack],
            )
            .await?;
            Ok(Some(ApplyAnswer {
                v: MessageVersion,
                ok: true,
            }))
        })
    }
}
