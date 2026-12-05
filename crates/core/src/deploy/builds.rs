//! Builds, and the kept files of each in the cache of this machine.
//!
//! The kept files of a build live in `builds/<digest>/` of the cache, at
//! their paths from the root of the repository. The folder appears whole or
//! not at all.

use std::path::{Path, PathBuf};

use urepo_api::{Build, BuildQuestion, Commit, Deploy, Project, ProjectPlace};
use urepo_sys::place_folder;

use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;
use crate::files;
use crate::hash;

impl Deployer<'_> {
    /// The folder of the kept files of the build with `digest`.
    pub(crate) fn build_folder(&self, digest: &str) -> PathBuf {
        self.cache.join("builds").join(digest)
    }

    /// Makes a build of `project` at `commit` with `deploy`, from the folder
    /// of the repository, and keeps its files.
    pub(crate) async fn make_build(
        &self,
        project: &Project,
        deploy: &dyn Deploy,
        commit: &Commit,
    ) -> Result<Build, DeployError> {
        let question = BuildQuestion {
            root: self.root.clone(),
            project: place(project),
            commit: commit.clone(),
        };
        let answer = deploy.build(self.sys, &question, self.tasks).await?;
        if answer.keep.is_empty() {
            return Err(DeployError::Failed(format!(
                "the {} build of {} keeps no files",
                deploy.name(),
                project.name
            )));
        }
        let digest = self.digest(&self.root, &answer.keep)?;
        let sys = self.sys;
        let root = &self.root;
        place_folder(sys, &self.build_folder(&digest), |folder| {
            files::copy(sys, root, folder, &answer.keep).map(|_| ())
        })?;
        Ok(Build {
            project: project.name.clone(),
            commit: commit.clone(),
            digest,
            keep: answer.keep,
        })
    }

    /// The digest of the files at or below `keep`, from `base`: the root of
    /// the repository, or the folder of a kept build.
    pub(crate) fn digest(&self, base: &Path, keep: &[String]) -> Result<String, DeployError> {
        let mut entries: Vec<(String, String)> = Vec::new();
        for kept in keep {
            let path = base.join(kept);
            for file in files::below(self.sys, &path)? {
                let full = if file.as_os_str().is_empty() {
                    path.clone()
                } else {
                    path.join(&file)
                };
                let relative = Path::new(kept)
                    .join(file)
                    .to_string_lossy()
                    .replace('\\', "/");
                entries.push((relative, hash::bytes(&self.sys.read(&full)?)));
            }
        }
        if entries.is_empty() {
            return Err(DeployError::Failed(format!(
                "the build wrote no file in {}",
                keep.join(", ")
            )));
        }
        entries.sort();
        Ok(hash::json(&entries))
    }
}

/// `project`, as a deploy extension sees it.
pub(crate) fn place(project: &Project) -> ProjectPlace {
    ProjectPlace {
        name: project.name.clone(),
        path: project.path.clone(),
    }
}
