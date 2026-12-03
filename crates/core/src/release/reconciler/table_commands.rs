//! The commands of a release table, `apply`, `current` and `plan`, or the
//! answers of the extension `use` names in their place.
//!
//! An inline command runs as `sh -c` in the workspace root of the checkout the
//! release runs in, after urepo replaces `{project}`, `{environment}`,
//! `{instance}`, `{commit}`, `{from}` (`plan` and `apply` only) and
//! `{image:NAME}`. Any other text in braces, such
//! as `${HOME}`, is left to the shell. `plan` and `apply` run in a
//! [`Checkout`] of the target commit, so what they deploy is that commit's
//! files; `current` runs in the workspace. The tasks of the table's `prepare`
//! run in that checkout first. An extension gets the same root and the
//! project's folder in its request.
//!
//! It sees the caller's whole environment with the tools the lock pins for
//! the project first on `PATH`, as `urepo tool run` gives them, unlike a
//! cached task which starts from an empty environment so its key captures
//! every variable it reads. An extension's processes see the same.
//! Nothing a release command prints is stored under a key, and it runs in the
//! release job, the only place deployment credentials exist, so whatever
//! credentials the repository's deploy tooling reads must reach it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use urepo_sys::{Command, Sys, Variables};

use crate::error::Error;
use crate::extension::{
    ApplyRequest, CurrentRequest, Extension, MessageVersion, PlanRequest, Registry, Step,
};
use crate::graph::Graph;
use crate::model::{Commit, ImageName, InstanceName, relative_path};
use crate::release::capabilities::capabilities::Reach;
use crate::release::capabilities::history::History;
use crate::release::release_error::ReleaseError;
use crate::release::subject::Subject;

/// How applying one instance ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    /// The command or the extension reported success.
    Succeeded,
    /// It failed; this is what it wrote, or why it did not run.
    Failed(String),
}

/// Where the steps of a release at one commit run: the workspace itself when
/// its checkout is that commit, otherwise the commit's tree that the history
/// checks out beside it until [`close`](Self::close).
pub(crate) struct Checkout {
    /// The workspace root the steps run in.
    pub(crate) root: PathBuf,
    /// Whether `root` is a tree to remove.
    tree: bool,
}

impl Checkout {
    /// The checkout of `commit` for the workspace of `graph`.
    ///
    /// # Errors
    ///
    /// When git fails, such as for a commit a shallow clone lacks.
    pub(crate) async fn of(
        sys: &dyn Sys,
        graph: &Graph,
        history: &dyn History,
        commit: &Commit,
    ) -> Result<Self, Error> {
        Ok(match history.checkout(sys, commit).await? {
            Some(root) => Self { root, tree: true },
            None => Self {
                root: graph.workspace().folder.clone(),
                tree: false,
            },
        })
    }

    /// Removes the commit's tree, if one was checked out.
    ///
    /// # Errors
    ///
    /// When the tree cannot be removed.
    pub(crate) async fn close(self, sys: &dyn Sys, history: &dyn History) -> Result<(), Error> {
        if self.tree {
            history.close(sys, &self.root).await?;
        }
        Ok(())
    }
}

/// The project's folder of `subject` as a request writes it.
fn path(subject: &Subject<'_>) -> String {
    relative_path::shown(&relative_path::slashed(&subject.project.folder)).to_owned()
}

/// What `plan` printed for one instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "content", rename_all = "snake_case")]
pub enum PlanOutput {
    /// The standard output of the release table's `plan` command.
    Text(String),
    /// The steps the extension answered.
    Steps(Vec<Step>),
}

/// The values of the placeholders of one instance.
pub(crate) struct Placeholders<'call> {
    /// The release.
    pub(crate) subject: &'call Subject<'call>,
    /// The instance, `None` for the unnamed one.
    pub(crate) instance: Option<&'call InstanceName>,
    /// The commit, `None` for `current`, which has none.
    pub(crate) commit: Option<&'call Commit>,
    /// The commit live on the instance before the release, `None` when none
    /// is. `{from}` is empty then, and unknown for `current`.
    pub(crate) from: Option<&'call Commit>,
    /// The trusted digest of each image the command names.
    pub(crate) images: &'call BTreeMap<ImageName, String>,
}

impl Placeholders<'_> {
    /// `template` with every known placeholder replaced.
    pub(crate) fn fill(&self, template: &str) -> String {
        let mut filled = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            filled.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let value = after
                .find('}')
                .and_then(|close| Some((self.value(&after[..close])?, close)));
            match value {
                Some((value, close)) => {
                    filled.push_str(&value);
                    rest = &after[close + 1..];
                }
                None => {
                    filled.push('{');
                    rest = after;
                }
            }
        }
        filled.push_str(rest);
        filled
    }

    fn value(&self, name: &str) -> Option<String> {
        match name {
            "project" => Some(self.subject.project.name.to_string()),
            "environment" => Some(self.subject.environment.name.to_string()),
            "instance" => Some(self.instance.map(ToString::to_string).unwrap_or_default()),
            "commit" => self.commit.map(ToString::to_string),
            "from" => self
                .commit
                .map(|_| self.from.map(ToString::to_string).unwrap_or_default()),
            _ => {
                let image: ImageName = name.strip_prefix("image:")?.parse().ok()?;
                self.images.get(&image).cloned()
            }
        }
    }
}

/// The images whose digests a release of `subject` passes on: every
/// `{image:NAME}` of the `apply` command, and every image of the project
/// when an extension applies it.
pub(crate) fn images_named(subject: &Subject<'_>) -> BTreeSet<ImageName> {
    let mut names: BTreeSet<ImageName> = BTreeSet::new();
    if subject.table.extension.is_some() {
        names.extend(subject.project.images.keys().cloned());
    }
    let mut rest = subject.table.apply.as_deref().unwrap_or_default();
    while let Some(start) = rest.find("{image:") {
        let after = &rest[start + "{image:".len()..];
        let Some(close) = after.find('}') else {
            break;
        };
        if let Ok(name) = after[..close].parse() {
            names.insert(name);
        }
        rest = &after[close..];
    }
    names
}

/// The trusted digest of every image in `names` at `commit`, or the first
/// image that has none, as a sentence.
pub(crate) async fn digests(
    sys: &dyn Sys,
    capabilities: Reach<'_>,
    subject: &Subject<'_>,
    names: &BTreeSet<ImageName>,
    commit: &Commit,
) -> Result<Result<BTreeMap<ImageName, String>, String>, ReleaseError> {
    let mut digests = BTreeMap::new();
    for name in names {
        let digest = capabilities
            .trusted
            .image_digest(sys, &subject.project.name, name, commit)
            .await?;
        let Some(digest) = digest else {
            return Ok(Err(format!(
                "the image `{name}` of {} has no trusted digest for {commit}",
                subject.project.name
            )));
        };
        digests.insert(name.clone(), digest);
    }
    Ok(Ok(digests))
}

/// Applies one instance.
pub(crate) async fn apply(
    sys: &dyn Sys,
    registry: &Registry,
    placeholders: &Placeholders<'_>,
    root: &Path,
) -> Result<Applied, ReleaseError> {
    let subject = placeholders.subject;
    if let Some(extension) = extension(registry, subject)? {
        let request = ApplyRequest {
            v: MessageVersion,
            project: subject.project.name.clone(),
            root: root.to_string_lossy().into_owned(),
            path: path(subject),
            environment: subject.environment.name.clone(),
            instance: placeholders.instance.cloned(),
            commit: placeholders
                .commit
                .expect("an instance is applied at a commit")
                .clone(),
            images: placeholders.images.clone(),
        };
        match extension.apply(sys, &request).await {
            Ok(Some(answer)) if answer.ok => return Ok(Applied::Succeeded),
            Ok(Some(_)) => {
                return Ok(Applied::Failed(format!(
                    "the extension `{}` reported that the release failed",
                    extension.name()
                )));
            }
            Ok(None) => {}
            Err(error) => return Ok(Applied::Failed(error.to_string())),
        }
    }
    let Some(template) = &subject.table.apply else {
        return Err(ReleaseError::NoApply {
            project: subject.project.name.clone(),
            environment: subject.environment.name.clone(),
        });
    };
    let script = placeholders.fill(template);
    match run(sys, root, &script).await {
        Ok(ran) if ran.success => Ok(Applied::Succeeded),
        Ok(ran) => Ok(Applied::Failed(ran.output)),
        Err(error) => Ok(Applied::Failed(error.to_string())),
    }
}

/// The commit the platform reports live on one instance: `Some(None)` when
/// it reports none, and `None` when the release table has no `current`
/// command and its extension does not answer.
pub(crate) async fn current(
    sys: &dyn Sys,
    graph: &Graph,
    registry: &Registry,
    subject: &Subject<'_>,
    instance: Option<&InstanceName>,
) -> Result<Option<Option<Commit>>, Error> {
    if let Some(extension) = extension(registry, subject)? {
        let request = CurrentRequest {
            v: MessageVersion,
            project: subject.project.name.clone(),
            root: graph.workspace().folder.to_string_lossy().into_owned(),
            path: path(subject),
            environment: subject.environment.name.clone(),
            instance: instance.cloned(),
        };
        if let Some(answer) = extension.current(sys, &request).await? {
            return Ok(Some(answer.commit));
        }
    }
    let Some(template) = &subject.table.current else {
        return Ok(None);
    };
    let fail = |reason: String| ReleaseError::Command {
        address: subject.address(),
        key: "current",
        reason,
    };
    let no_images = BTreeMap::new();
    let script = Placeholders {
        subject,
        instance,
        commit: None,
        from: None,
        images: &no_images,
    }
    .fill(template);
    let ran = run(sys, &graph.workspace().folder, &script)
        .await
        .map_err(|error| fail(error.to_string()))?;
    if !ran.success {
        return Err(fail(ran.output).into());
    }
    let printed = ran.stdout.trim();
    if printed.is_empty() {
        return Ok(Some(None));
    }
    let commit = printed
        .parse()
        .map_err(|error| fail(format!("it printed `{printed}`: {error}")))?;
    Ok(Some(Some(commit)))
}

/// What a release of one instance from `from` to `to` would do, run in the
/// checkout at `root`, or `None` when the table has no `plan` command and its
/// extension does not answer.
pub(crate) async fn plan(
    sys: &dyn Sys,
    registry: &Registry,
    subject: &Subject<'_>,
    instance: Option<&InstanceName>,
    from: Option<&Commit>,
    to: &Commit,
    root: &Path,
) -> Result<Option<PlanOutput>, Error> {
    if let Some(extension) = extension(registry, subject)? {
        let request = PlanRequest {
            v: MessageVersion,
            project: subject.project.name.clone(),
            root: root.to_string_lossy().into_owned(),
            path: path(subject),
            environment: subject.environment.name.clone(),
            instance: instance.cloned(),
            from: from.cloned(),
            to: to.clone(),
        };
        if let Some(answer) = extension.plan(sys, &request).await? {
            return Ok(Some(PlanOutput::Steps(answer.steps)));
        }
    }
    let Some(template) = &subject.table.plan else {
        return Ok(None);
    };
    let fail = |reason: String| ReleaseError::Command {
        address: subject.address(),
        key: "plan",
        reason,
    };
    let no_images = BTreeMap::new();
    let script = Placeholders {
        subject,
        instance,
        commit: Some(to),
        from,
        images: &no_images,
    }
    .fill(template);
    let ran = run(sys, root, &script)
        .await
        .map_err(|error| fail(error.to_string()))?;
    if !ran.success {
        return Err(fail(ran.output).into());
    }
    Ok(Some(PlanOutput::Text(ran.stdout)))
}

/// The extension `use` names, when the table names one.
fn extension<'registry>(
    registry: &'registry Registry,
    subject: &Subject<'_>,
) -> Result<Option<&'registry dyn Extension>, ReleaseError> {
    let Some(name) = &subject.table.extension else {
        return Ok(None);
    };
    registry
        .get(name)
        .map(Some)
        .ok_or_else(|| ReleaseError::UnknownExtension {
            project: subject.project.name.clone(),
            environment: subject.environment.name.clone(),
            extension: name.to_string(),
        })
}

/// What a finished command wrote and how it ended.
struct Ran {
    success: bool,
    stdout: String,
    /// Both streams in the order they arrived, for a report.
    output: String,
}

/// Runs `script` with `sh -c` in the workspace root `root`, with the
/// whole environment of `sys`, and waits for it.
async fn run(sys: &dyn Sys, root: &Path, script: &str) -> urepo_sys::Result<Ran> {
    let command = Command {
        variables: Variables::all(sys).into(),
        ..Command::shell(script, root.to_path_buf())
    };
    let finished = sys.spawn(command)?.finish().await?;
    let mut output = String::from_utf8_lossy(&finished.interleaved())
        .trim_end()
        .to_owned();
    if !finished.exit.success() && output.is_empty() {
        output = finished.exit.to_string();
    }
    Ok(Ran {
        success: finished.exit.success(),
        stdout: String::from_utf8_lossy(&finished.stdout()).into_owned(),
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Environment, Gates, Instances, Origin, Project, ReleaseTable, Wave};

    #[test]
    fn a_template_keeps_braces_it_does_not_know() {
        let mut images = BTreeMap::new();
        images.insert("api".parse().unwrap(), "sha256:41d7".to_owned());
        let filled = fill_with(
            "deploy {project} {environment} '{instance}' {commit} {image:api} ${HOME} {other}",
            &images,
            None,
        );
        assert_eq!(
            filled,
            "deploy hub prod '' 7c1e0d4a sha256:41d7 ${HOME} {other}"
        );
    }

    #[test]
    fn from_is_the_live_commit_or_empty() {
        let images = BTreeMap::new();
        let live = "5b02a91c".parse().unwrap();
        assert_eq!(
            fill_with("diff '{from}' {commit}", &images, Some(&live)),
            "diff '5b02a91c' 7c1e0d4a"
        );
        assert_eq!(
            fill_with("diff '{from}' {commit}", &images, None),
            "diff '' 7c1e0d4a"
        );
    }

    /// Fills `template` for `hub@prod` at `7c1e0d4a` from `from`, unnamed
    /// instance.
    fn fill_with(
        template: &str,
        images: &BTreeMap<ImageName, String>,
        from: Option<&Commit>,
    ) -> String {
        let project = Project {
            name: "hub".parse().unwrap(),
            folder: "hub".into(),
            origin: Origin::Explicit,
            depends: Vec::new(),
            requires: Vec::new(),
            tools: BTreeMap::new(),
            variables: BTreeMap::new(),
            tasks: BTreeMap::new(),
            images: BTreeMap::new(),
            stack: None,
            releases: BTreeMap::new(),
        };
        let environment = Environment {
            name: "prod".parse().unwrap(),
            source: None,
            auto: false,
            pushes: false,
            gates: Gates::default(),
        };
        let table = ReleaseTable {
            environment: environment.name.clone(),
            extension: None,
            apply: Some(template.to_owned()),
            current: None,
            plan: None,
            prepare: Vec::new(),
            before: Vec::new(),
            finally: Vec::new(),
            instances: Instances::Unnamed,
            rollout: Wave::single(),
            runner: "ubuntu-latest".to_owned(),
            gates: Gates::default(),
        };
        let subject = Subject {
            project: &project,
            environment: &environment,
            table: &table,
        };
        let commit = "7c1e0d4a".parse().unwrap();
        Placeholders {
            subject: &subject,
            instance: None,
            commit: Some(&commit),
            from,
            images,
        }
        .fill(template)
    }
}
