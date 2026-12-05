//! Builds, and the kept files of each in the cache of this machine.
//!
//! The kept files of a build live in `builds/<digest>/` of the cache, at
//! their paths from the root of the repository. The folder appears whole or
//! not at all.

use std::path::{Path, PathBuf};

use urepo_api::{
    Build, BuildQuestion, Builds, Commit, Deploy, ExtensionError, Forge, Project, ProjectPlace,
    Tasks,
};
use urepo_sys::{BoxFuture, Sys, place_folder};

use crate::files;
use crate::hash;

/// The builds of one repository, kept in the cache of this machine.
pub struct Local<'local> {
    sys: &'local dyn Sys,
    root: PathBuf,
    cache: PathBuf,
    tasks: &'local dyn Tasks,
    forge: &'local dyn Forge,
}

impl<'local> Local<'local> {
    /// The builds of the repository at `root`, kept in `builds/` of `cache`,
    /// made with the tasks of `tasks`, with images in the registry of
    /// `forge`.
    #[must_use]
    pub fn new(
        sys: &'local dyn Sys,
        root: &Path,
        cache: &Path,
        tasks: &'local dyn Tasks,
        forge: &'local dyn Forge,
    ) -> Self {
        Self {
            sys,
            root: root.to_path_buf(),
            cache: cache.to_path_buf(),
            tasks,
            forge,
        }
    }

    /// The folder of the kept files of the build with `digest`.
    fn folder(&self, digest: &str) -> PathBuf {
        self.cache.join("builds").join(digest)
    }

    /// Where the images of `project` go, or `None` when the forge has no
    /// registry yet.
    async fn registry(&self, project: &str) -> Result<Option<String>, ExtensionError> {
        match self.forge.registry(self.sys, project).await {
            Ok(registry) => Ok(Some(registry)),
            Err(ExtensionError::NotBuilt { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn make_build(
        &self,
        project: &Project,
        deploy: &dyn Deploy,
        commit: &Commit,
        environment: Option<&str>,
    ) -> Result<Build, ExtensionError> {
        let question = BuildQuestion {
            root: self.root.clone(),
            context: self.root.clone(),
            project: ProjectPlace::of(project),
            commit: commit.clone(),
            environment: environment.map(str::to_owned),
            registry: self.registry(&project.name).await?,
            registry_login: self.forge.registry_login(self.sys),
        };
        let answer = deploy
            .build(self.sys, &question, self.tasks)
            .await
            .map_err(|source| {
                ExtensionError::new(format!("the build of {} failed: {source}", project.name))
            })?;
        let empty = || {
            ExtensionError::new(format!(
                "the {deploy} build of {project} keeps no files and pushed no image\n  fix: make the build task of {project} write the files that {deploy} deploys",
                deploy = deploy.name(),
                project = project.name,
            ))
        };
        if let Some(image) = answer.image {
            let digest = image
                .rsplit_once('@')
                .map(|(_, digest)| digest.to_owned())
                .filter(|digest| !digest.is_empty() && answer.keep.is_empty())
                .ok_or_else(empty)?;
            return Ok(Build {
                project: project.name.clone(),
                commit: commit.clone(),
                digest,
                keep: Vec::new(),
                image: Some(image),
            });
        }
        if answer.keep.is_empty() {
            return Err(empty());
        }
        let digest = self.digest(&self.root, &answer.keep)?.ok_or_else(empty)?;
        let sys = self.sys;
        let root = &self.root;
        place_folder(sys, &self.folder(&digest), |folder| {
            files::copy(sys, root, folder, &answer.keep).map(|_| ())
        })
        .map_err(machine)?;
        Ok(Build {
            project: project.name.clone(),
            commit: commit.clone(),
            digest,
            keep: answer.keep,
            image: None,
        })
    }

    /// The digest of the files at or below `keep`, from `base`: the root of
    /// the repository, or the folder of a kept build. It is `None` when no
    /// file is there.
    fn digest(&self, base: &Path, keep: &[String]) -> Result<Option<String>, ExtensionError> {
        let mut entries: Vec<(String, String)> = Vec::new();
        for kept in keep {
            let path = base.join(kept);
            for file in files::below(self.sys, &path).map_err(machine)? {
                let full = if file.as_os_str().is_empty() {
                    path.clone()
                } else {
                    path.join(&file)
                };
                let relative = Path::new(kept)
                    .join(file)
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = self.sys.read(&full).map_err(machine)?;
                entries.push((relative, hash::bytes(&bytes)));
            }
        }
        if entries.is_empty() {
            return Ok(None);
        }
        entries.sort();
        Ok(Some(hash::json(&entries)))
    }

    /// The folder of the kept files of `build`, when they are on this
    /// machine and are the files of that build. A build that is an image
    /// keeps no files.
    fn find(&self, build: &Build) -> Result<PathBuf, ExtensionError> {
        let folder = self.folder(&build.digest);
        if build.image.is_some() && build.keep.is_empty() {
            return Ok(folder);
        }
        let missing = || {
            ExtensionError::new(format!(
                "the files of the build of {} at {} are not on this machine, or are not the files of that build: urepo keeps the files of a build only on the machine that made it\n  fix: run each deploy job on one machine that keeps ~/.urepo/cache, with runner in [check] of urepo.toml",
                build.project,
                build.commit.short()
            ))
        };
        let named = !build.digest.is_empty() && build.digest.chars().all(|c| c.is_ascii_hexdigit());
        if !named || build.keep.is_empty() {
            return Err(missing());
        }
        if self.digest(&folder, &build.keep)?.as_deref() != Some(build.digest.as_str()) {
            return Err(missing());
        }
        Ok(folder)
    }
}

impl Builds for Local<'_> {
    fn make<'a>(
        &'a self,
        project: &'a Project,
        deploy: &'a dyn Deploy,
        commit: &'a Commit,
        environment: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Build, ExtensionError>> {
        Box::pin(self.make_build(project, deploy, commit, environment))
    }

    fn files<'a>(&'a self, build: &'a Build) -> BoxFuture<'a, Result<PathBuf, ExtensionError>> {
        Box::pin(async move { self.find(build) })
    }

    fn context<'a>(
        &'a self,
        _project: &'a Project,
    ) -> BoxFuture<'a, Result<PathBuf, ExtensionError>> {
        Box::pin(async move { Ok(self.root.clone()) })
    }
}

/// A file of the cache that cannot be read or written.
fn machine(error: urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "{error}\n  fix: give urepo the right to write ~/.urepo/cache"
    ))
}
