//! The artifacts of the runs of the repository: the list by name, and the
//! files of one artifact.

use std::io::{Cursor, Read};

use serde::Deserialize;
use urepo_api::ExtensionError;
use urepo_sys::{Method, percent_encode};

use crate::api::Api;

/// The artifacts that one call lists, the most that GitHub gives.
const PAGE: usize = 100;

/// An artifact, as far as urepo reads it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Artifact {
    pub(crate) id: u64,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) expired: bool,
    pub(crate) archive_download_url: String,
    /// The run that uploaded it, or `None` when GitHub does not say.
    #[serde(default)]
    pub(crate) workflow_run: Option<RunOf>,
}

/// The run of an artifact.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RunOf {
    pub(crate) id: u64,
}

#[derive(Deserialize)]
struct Listed {
    artifacts: Vec<Artifact>,
}

/// Every artifact of the repository named `name`, of any run, newest first.
pub(crate) async fn named(api: &Api<'_>, name: &str) -> Result<Vec<Artifact>, ExtensionError> {
    let mut found = Vec::new();
    for page in 1.. {
        let listed: Listed = api
            .get(&format!(
                "{}?name={}&per_page={PAGE}&page={page}",
                api.repository("/actions/artifacts"),
                percent_encode(name),
            ))
            .await?;
        let last = listed.artifacts.len() < PAGE;
        found.extend(listed.artifacts);
        if last {
            break;
        }
    }
    found.sort_by_key(|artifact| std::cmp::Reverse(artifact.id));
    Ok(found)
}

/// The artifacts of the run `run` named `name`.
pub(crate) async fn of_run(
    api: &Api<'_>,
    run: u64,
    name: &str,
) -> Result<Vec<Artifact>, ExtensionError> {
    let listed: Listed = api
        .get(&format!(
            "{}?name={}&per_page={PAGE}",
            api.repository(&format!("/actions/runs/{run}/artifacts")),
            percent_encode(name),
        ))
        .await?;
    Ok(listed.artifacts)
}

/// Each file of `artifact` whose name ends with `.json`, by name, as text.
/// `fix` is the fix of an artifact that cannot be read.
pub(crate) async fn json_files(
    api: &Api<'_>,
    artifact: &Artifact,
    fix: &str,
) -> Result<Vec<(String, String)>, ExtensionError> {
    let archive = api
        .send(Method::Get, &artifact.archive_download_url, None)
        .await?;
    let name = &artifact.name;
    let unreadable = |reason: String| {
        ExtensionError::new(format!(
            "the artifact {name} cannot be read: {reason}\n  fix: {fix}"
        ))
    };
    let mut zip = zip::ZipArchive::new(Cursor::new(archive.body))
        .map_err(|error| unreadable(error.to_string()))?;
    let mut files = Vec::new();
    for index in 0..zip.len() {
        let mut file = zip
            .by_index(index)
            .map_err(|error| unreadable(error.to_string()))?;
        let path = file
            .name()
            .map_err(|error| unreadable(error.to_string()))?
            .into_owned();
        if !path.ends_with(".json") {
            continue;
        }
        let mut text = String::new();
        file.read_to_string(&mut text)
            .map_err(|error| unreadable(error.to_string()))?;
        files.push((path, text));
    }
    Ok(files)
}
