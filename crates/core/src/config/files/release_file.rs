//! A release file: the desired commit of one project in one environment.

use std::path::PathBuf;

use serde::Serialize;
use toml_edit::{Array, DocumentMut, value};

use crate::config::problem::Problem;
use crate::config::reader::Reader;
use crate::model::{Commit, EnvironmentName, Gate, ProjectName};

/// The keys of a release file.
const KEYS: [&str; 4] = ["commit", "requested_by", "override", "reason"];

/// The file `.urepo/releases/<environment>/<project>.toml`. A project name
/// with `/` is a path of folders, so `hub/api` in `prod` is
/// `.urepo/releases/prod/hub/api.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseFile {
    /// The environment, from the file's folder.
    pub environment: EnvironmentName,
    /// The project, from the file's path below the environment's folder.
    pub project: ProjectName,
    /// `commit`: the commit to release.
    pub commit: Commit,
    /// `requested_by`: who asked for the release.
    pub requested_by: Option<String>,
    /// `override`: the gates the release waives.
    #[serde(rename = "override")]
    pub overrides: Option<Vec<Gate>>,
    /// `reason`: why, required when `override` is not empty.
    pub reason: Option<String>,
}

impl ReleaseFile {
    /// The folder of release files, relative to the workspace root.
    pub const FOLDER: &'static str = ".urepo/releases";

    /// The path of the release file of `project` in `environment`, relative
    /// to the workspace root.
    #[must_use]
    pub fn path(environment: &EnvironmentName, project: &ProjectName) -> PathBuf {
        PathBuf::from(format!(
            "{}/{}/{}.toml",
            Self::FOLDER,
            environment.as_str(),
            project.as_str(),
        ))
    }

    /// Reads the release file of `project` in `environment`.
    ///
    /// # Errors
    ///
    /// Every problem of the file, when it has any: a missing `commit`, a gate
    /// that cannot be waived, or an `override` without a `reason`.
    pub fn parse(
        source: &str,
        environment: EnvironmentName,
        project: ProjectName,
    ) -> Result<Self, Vec<Problem>> {
        let mut reader = Reader::new(source);
        let Some(document) = reader.document() else {
            return Err(reader.into_problems());
        };
        let top = Reader::top(&document);
        reader.known_keys(&top, &KEYS);
        let commit = reader.parsed(&top, "commit");
        let commit = reader.require(&top, "commit", commit);
        let requested_by = reader.string(&top, "requested_by");
        let overrides: Option<Vec<Gate>> = reader.parsed_list(&top, "override");
        let reason = reader.string(&top, "reason");
        let (unwaivable, no_reason) =
            Gate::check_waiver(overrides.as_deref().unwrap_or_default(), reason.as_deref());
        for gate in unwaivable {
            reader.invalid(
                &top,
                "override",
                format!("the gate `{gate}` cannot be waived"),
            );
        }
        if no_reason {
            reader.invalid(
                &top,
                "reason",
                "a release that waives a gate gives a reason",
            );
        }
        reader.finish(commit.map(|commit| Self {
            environment,
            project,
            commit,
            requested_by,
            overrides,
            reason,
        }))
    }

    /// Renders the release file in canonical key order (`commit`,
    /// `requested_by`, `override`, `reason`).
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut document = DocumentMut::new();
        document["commit"] = value(self.commit.as_str());
        if let Some(requested_by) = &self.requested_by {
            document["requested_by"] = value(requested_by.as_str());
        }
        if let Some(overrides) = &self.overrides {
            let gates: Array = overrides.iter().map(|gate| gate.as_str()).collect();
            document["override"] = value(gates);
        }
        if let Some(reason) = &self.reason {
            document["reason"] = value(reason.as_str());
        }
        document.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Result<ReleaseFile, Vec<Problem>> {
        ReleaseFile::parse(source, "prod".parse().unwrap(), "hub".parse().unwrap())
    }

    #[test]
    fn a_nested_project_is_a_path_of_folders() {
        let path = ReleaseFile::path(&"prod".parse().unwrap(), &"hub/api".parse().unwrap());
        assert_eq!(path, PathBuf::from(".urepo/releases/prod/hub/api.toml"));
    }

    #[test]
    fn checks_and_approvals_cannot_be_waived() {
        let problems =
            parse("commit = \"7c1e0d4a9b1f\"\noverride = [\"checks\"]\nreason = \"x\"\n")
                .unwrap_err();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].to_string().contains("cannot be waived"));
    }

    #[test]
    fn a_waiver_needs_a_reason() {
        let problems = parse("commit = \"7c1e0d4a9b1f\"\noverride = [\"window\"]\nreason = \"\"\n")
            .unwrap_err();
        assert_eq!(problems[0].kind.key(), Some("reason"));
    }

    #[test]
    fn a_release_file_writes_what_it_reads() {
        let file = parse("commit = \"7c1e0d4a9b1f\"\nrequested_by = \"felipe\"\noverride = [\"after\"]\nreason = \"urgent\"\n").unwrap();
        assert_eq!(parse(&file.to_toml()).unwrap(), file);
    }
}
