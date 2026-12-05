//! The record that a deploy trusts: what the deploy jobs of `main` left.
//!
//! Anyone with write access to a repository can make a GitHub deployment,
//! from any branch. So a deployment only shows a deploy to people. A deploy
//! job writes each deploy that it adds or changes as `<id>.json` in the
//! folder of `UREPO_DEPLOYS`, and uploads that folder as the artifact
//! `urepo-deploys-<environment>-<attempt>` of its run, when its ref is the
//! branch `main`. urepo finds those artifacts by name in the list of the
//! repository, and trusts one only when its run is a trusted run of the
//! deploy workflow, in `trust`. No API uploads an artifact to a run from
//! outside it. An artifact uploads when its job ends, so a deploy that an
//! artifact holds as running did not end: it failed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use urepo_api::{DeployRecord, DeployState, ExtensionError};
use urepo_sys::{Kind, Sys};

use super::DEPLOY_EVENTS;
use crate::GitHub;
use crate::artifact;
use crate::trust;

/// The variable that names the folder where a deploy job writes its deploys.
pub(crate) const FOLDER: &str = "UREPO_DEPLOYS";

/// The start of the name of each artifact that holds deploys.
const ARTIFACT: &str = "urepo-deploys-";

/// The path of the deploy workflow.
const WORKFLOW: &str = ".github/workflows/deploy.yml";

/// What the trusted runs uploaded for one environment.
#[derive(Clone, Debug, Default)]
pub(crate) struct Uploaded {
    /// Each deploy, with the number of the run that uploaded it.
    pub(crate) deploys: Vec<(u64, DeployRecord)>,
    /// The newest trusted run whose deploys expired, or 0. urepo knows
    /// nothing of the deploys of that run and of older runs.
    pub(crate) cut: u64,
}

/// What the trusted runs of the deploy workflow uploaded for `environment`:
/// each artifact `urepo-deploys-<environment>-<attempt>`, for each attempt
/// until one has no artifact.
pub(crate) async fn uploaded(
    forge: &GitHub,
    sys: &dyn Sys,
    environment: &str,
) -> Result<Uploaded, ExtensionError> {
    let api = forge.api(sys).await?;
    let line = forge.main_line(sys).await?;
    let mut trusted: BTreeMap<u64, bool> = BTreeMap::new();
    let mut found = Uploaded::default();
    for attempt in 1.. {
        let name = format!("{ARTIFACT}{environment}-{attempt}");
        let artifacts = artifact::named(&api, &name).await?;
        if artifacts.is_empty() {
            break;
        }
        for uploaded in artifacts {
            let Some(run) = uploaded.workflow_run.as_ref().map(|run| run.id) else {
                continue;
            };
            let trusted = match trusted.get(&run) {
                Some(trusted) => *trusted,
                None => {
                    let read = trust::run(&api, run).await?;
                    let answer = read.trusted(WORKFLOW, &DEPLOY_EVENTS, line);
                    trusted.insert(run, answer);
                    answer
                }
            };
            if !trusted || uploaded.name != name {
                continue;
            }
            if uploaded.expired {
                found.cut = found.cut.max(run);
                continue;
            }
            let fix = format!(
                "delete the artifact {name} of run {run} on GitHub, and deploy to {environment} again"
            );
            for (_, text) in artifact::json_files(&api, &uploaded, &fix).await? {
                let deploy: DeployRecord = serde_json::from_str(&text).map_err(|error| {
                    ExtensionError::new(format!(
                        "the deploys that run {run} of the deploy workflow wrote cannot be read: {error}\n  fix: {fix}"
                    ))
                })?;
                found.deploys.push((run, deploy));
            }
        }
    }
    Ok(found)
}

/// The deploys of `project` to `environment` in `uploaded`, and those that
/// this job wrote in `own`, newest first by their id. A deploy that an
/// artifact holds as running failed, unless another artifact holds its
/// end.
pub(crate) fn of(
    uploaded: &Uploaded,
    own: Vec<DeployRecord>,
    project: &str,
    environment: &str,
) -> Vec<DeployRecord> {
    let ours = |deploy: &DeployRecord| {
        deploy.environment == environment && deploy.build.project == project
    };
    let mut by_id: BTreeMap<(u64, String), DeployRecord> = BTreeMap::new();
    for (_, deploy) in uploaded
        .deploys
        .iter()
        .filter(|(run, deploy)| *run > uploaded.cut && ours(deploy))
    {
        let key = (deploy.id.parse().unwrap_or(0), deploy.id.clone());
        let mut deploy = deploy.clone();
        if deploy.state == DeployState::Running {
            if by_id.contains_key(&key) {
                continue;
            }
            deploy.state = DeployState::Failed;
        }
        by_id.insert(key, deploy);
    }
    for deploy in own.into_iter().filter(|deploy| ours(deploy)) {
        by_id.insert((deploy.id.parse().unwrap_or(0), deploy.id.clone()), deploy);
    }
    by_id.into_values().rev().collect()
}

/// The deploys that this job wrote in `folder`.
pub(crate) fn written(sys: &dyn Sys, folder: &Path) -> Result<Vec<DeployRecord>, ExtensionError> {
    let entries = match sys.list(folder) {
        Ok(entries) => entries,
        Err(urepo_sys::Error::NotFound { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(cannot_write(folder, &error)),
    };
    entries
        .into_iter()
        .filter(|entry| entry.kind == Kind::File && entry.name.ends_with(".json"))
        .map(|entry| read(sys, &folder.join(&entry.name)))
        .collect()
}

/// The deploy in the file `path` that this job wrote.
fn read(sys: &dyn Sys, path: &Path) -> Result<DeployRecord, ExtensionError> {
    let bytes = sys.read(path).map_err(|error| cannot_write(path, &error))?;
    serde_json::from_slice(&bytes).map_err(|error| {
        ExtensionError::new(format!(
            "{} cannot be read: {error}\n  fix: remove it, and deploy again",
            path.display()
        ))
    })
}

/// The folder of this job, from `UREPO_DEPLOYS`, or `None` outside a deploy
/// job.
pub(crate) fn folder(sys: &dyn Sys) -> Option<PathBuf> {
    sys.variable(FOLDER)
        .filter(|folder| !folder.trim().is_empty())
        .map(PathBuf::from)
}

/// Writes `deploy` as `<id>.json` in `folder`, in place of what was there.
pub(crate) fn write(
    sys: &dyn Sys,
    folder: &Path,
    deploy: &DeployRecord,
) -> Result<(), ExtensionError> {
    let path = folder.join(format!("{}.json", deploy.id));
    let bytes = serde_json::to_vec(deploy).expect("a deploy is JSON");
    sys.create_folder(folder)
        .and_then(|()| urepo_sys::replace(sys, &path, &bytes))
        .map_err(|error| cannot_write(&path, &error))
}

/// Sets the state of the deploy `id` that this job wrote in `folder`. A
/// deploy that another job wrote is in the record of that job, and stays.
pub(crate) fn set_state(
    sys: &dyn Sys,
    folder: &Path,
    id: &str,
    state: DeployState,
) -> Result<(), ExtensionError> {
    let path = folder.join(format!("{id}.json"));
    if sys
        .metadata(&path)
        .map_err(|error| cannot_write(&path, &error))?
        .is_none()
    {
        return Ok(());
    }
    let mut deploy = read(sys, &path)?;
    deploy.state = state;
    write(sys, folder, &deploy)
}

fn cannot_write(path: &Path, error: &urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "urepo cannot keep the deploys of this job in {}: {error}\n  fix: set {FOLDER} to a folder that the job can write",
        path.display()
    ))
}
