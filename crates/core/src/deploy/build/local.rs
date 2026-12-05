//! Builds, the kept files of each in the cache of this machine and in the
//! bucket of `[cache]`, `{context}`, and the folder of a build.
//!
//! A build lives in `builds/<name>/` of the cache: its kept files, each at
//! its path from the root of the repository. The name comes from the whole
//! build. `{context}` of a project for `build` lives in
//! `contexts/<digest>/`. The folder of a build, which a deploy uses, is the
//! repository at the commit of the build, written from git in
//! `trees/<random>/`, with the kept files. Each folder appears whole or not
//! at all.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use urepo_api::path::{below, inside, join};
use urepo_api::{
    Bucket, Build, BuildQuestion, Builds, Commit, Deploy, Entered, ExtensionError, Forge, History,
    Project, ProjectPlace, Tasks,
};
use urepo_sys::{BoxFuture, Found, Put, Sys, partial, place_folder};

use crate::checkout::Checkout;
use crate::deploy::build::bucket;
use crate::files;
use crate::hash;
use crate::links;
use crate::output::{self, Against, Refusal};

/// How long this machine keeps a build.
const KEEP_BUILD: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// How long a `{context}` or a folder of a build stays, which a deploy
/// that stopped left.
const KEEP_FOLDER: Duration = Duration::from_secs(24 * 60 * 60);

/// The builds of one repository, kept in the cache of this machine, and in
/// the bucket of `[cache]` when the file names one.
pub struct Local<'local> {
    sys: &'local dyn Sys,
    root: PathBuf,
    cache: PathBuf,
    tracked: &'local [String],
    projects: &'local [Project],
    tasks: &'local dyn Tasks,
    forge: &'local dyn Forge,
    bucket: Option<&'local dyn Bucket>,
    history: &'local dyn History,
}

impl<'local> Local<'local> {
    /// The builds of the repository of `checkout`, kept in `cache/builds/`
    /// of its `~/.urepo` and in `bucket`, made with the tasks of `tasks`,
    /// with images in the registry of its forge, and with the files of each
    /// commit from `history`.
    #[must_use]
    pub fn new(
        checkout: &Checkout<'local>,
        tasks: &'local dyn Tasks,
        bucket: Option<&'local dyn Bucket>,
        history: &'local dyn History,
    ) -> Self {
        Self {
            sys: checkout.sys,
            root: checkout.root.to_path_buf(),
            cache: checkout.home.join("cache"),
            tracked: checkout.tracked,
            projects: checkout.projects,
            tasks,
            forge: checkout.extensions.forge.as_ref(),
            bucket,
            history,
        }
    }

    /// The folder of `build` in the cache. Its name comes from the whole
    /// build, with its project and its commit, so a build that urepo did not
    /// make names no folder.
    fn folder(&self, build: &Build) -> PathBuf {
        self.cache.join("builds").join(key(build))
    }

    /// Where the images of `project` go, or `None` when the forge has no
    /// registry.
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
        self.trim();
        let (context, context_digest) = self.place_context(project)?;
        let question = BuildQuestion {
            root: self.root.clone(),
            context,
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
        let wrong = |what: &str, fix: &str| {
            ExtensionError::new(format!(
                "the {deploy} build of {project} {what}\n  fix: {fix}",
                deploy = deploy.name(),
                project = project.name,
            ))
        };
        if answer.image.is_some() && !answer.keep.is_empty() {
            return Err(wrong(
                "pushed an image and kept files, and a build is one of the two",
                &format!(
                    "make the build of {} push an image or keep files",
                    project.name
                ),
            ));
        }
        let keep = self.check_keep(project, deploy, &answer.keep)?;
        let build = match answer.image {
            Some(image) => Build {
                project: project.name.clone(),
                commit: commit.clone(),
                digest: image
                    .rsplit_once('@')
                    .map(|(_, digest)| digest.to_owned())
                    .filter(|digest| !digest.is_empty())
                    .ok_or_else(|| {
                        wrong(
                            "pushed an image and did not say which one",
                            "make the build give the image as name@sha256:...",
                        )
                    })?,
                keep: Vec::new(),
                image: Some(image),
            },
            None if answer.keep.is_empty() => Build {
                project: project.name.clone(),
                commit: commit.clone(),
                digest: hash::json(&(context_digest, environment)),
                keep: Vec::new(),
                image: None,
            },
            None => Build {
                project: project.name.clone(),
                commit: commit.clone(),
                digest: self.digest(&self.root, &keep)?.ok_or_else(|| {
                    wrong(
                        "keeps no files",
                        &format!(
                            "make the build of {} write the files that {} deploys",
                            project.name,
                            deploy.name()
                        ),
                    )
                })?,
                keep,
                image: None,
            },
        };
        if build.keep.is_empty() {
            return Ok(build);
        }
        let sys = self.sys;
        let root = &self.root;
        let folder = self.folder(&build);
        if sys.metadata(&folder).map_err(machine)?.is_some() && !self.holds(&build)? {
            sys.remove(&folder).map_err(machine)?;
        }
        place_folder(sys, &folder, |folder| {
            files::copy(sys, root, folder, &build.keep).map(|_| ())
        })
        .map_err(machine)?;
        if let Some(bucket) = self.bucket {
            bucket::put(sys, bucket, &folder, &key(&build), &build).await?;
        }
        Ok(build)
    }

    /// Removes a build that this machine kept longer than [`KEEP_BUILD`],
    /// and a `{context}` or a folder of a build older than [`KEEP_FOLDER`],
    /// which a deploy that stopped left. The bucket keeps the builds for
    /// the other machines.
    fn trim(&self) {
        let now = self.sys.wall().since_epoch();
        for (kind, kept) in [
            ("builds", KEEP_BUILD),
            ("contexts", KEEP_FOLDER),
            ("trees", KEEP_FOLDER),
        ] {
            let folder = self.cache.join(kind);
            for entry in self.sys.list(&folder).unwrap_or_default() {
                let path = folder.join(&entry.name);
                let old = self
                    .sys
                    .metadata(&path)
                    .ok()
                    .flatten()
                    .is_some_and(|found| now.saturating_sub(found.modified.since_epoch()) > kept);
                if old {
                    let _gone = self.sys.remove(&path);
                }
            }
        }
    }

    /// The paths of `keep` of `deploy`, from the root, each held to the rule of the
    /// outputs of a task of `project`: inside its folder, with no `..`, no
    /// folder of another project, no file that git tracks, and no symbolic
    /// link on the way.
    fn check_keep(
        &self,
        project: &Project,
        deploy: &dyn Deploy,
        keep: &[String],
    ) -> Result<Vec<String>, ExtensionError> {
        let folders: Vec<&str> = self
            .projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        let against = Against {
            folders: &folders,
            read: &[],
            tracked: self.tracked,
            disk: Some((self.sys, &self.root)),
        };
        let build = format!("the build of {}", project.name);
        keep.iter()
            .map(|kept| {
                let inside = if project.path == "." {
                    Some(kept.as_str())
                } else {
                    below(kept, &project.path)
                };
                let checked = inside
                    .ok_or(Refusal::NotInside)
                    .and_then(|inside| output::check(&against, &project.path, inside));
                checked
                    .map(|normal| join(&project.path, &normal))
                    .map_err(|refusal| {
                        let explained = refusal.explain(&build, kept);
                        let problem = explained.lines().next().unwrap_or_default();
                        ExtensionError::new(format!(
                            "{problem}\n  fix: make the {} build of {} keep only paths in the folder of {} that git does not track",
                            deploy.name(),
                            project.name,
                            project.name
                        ))
                    })
            })
            .collect()
    }

    /// The digest of the files at or below `keep`, from `base`: the root of
    /// the repository, or the folder of a kept build. It is `None` when no
    /// file is there.
    fn digest(&self, base: &Path, keep: &[String]) -> Result<Option<String>, ExtensionError> {
        let mut entries: Vec<(String, String)> = Vec::new();
        for kept in keep {
            for file in files::below(self.sys, &base.join(kept)).map_err(machine)? {
                let relative = Path::new(kept)
                    .join(file)
                    .to_string_lossy()
                    .replace('\\', "/");
                let found = content(self.sys, base, Path::new(&relative)).map_err(machine)?;
                entries.push((relative, found));
            }
        }
        if entries.is_empty() {
            return Ok(None);
        }
        entries.sort();
        Ok(Some(hash::json(&entries)))
    }

    /// Whether the folder of `build` is there and holds its kept files, by
    /// their content.
    fn holds(&self, build: &Build) -> Result<bool, ExtensionError> {
        let folder = self.folder(build);
        if self.sys.metadata(&folder).map_err(machine)?.is_none() {
            return Ok(false);
        }
        Ok(self.digest(&folder, &build.keep)?.as_deref() == Some(build.digest.as_str()))
    }

    /// The folder of the kept files of `build`, from this machine or from
    /// the bucket, or `None` when its files are in neither place. A build
    /// that keeps no files has an empty folder.
    async fn find(&self, build: &Build) -> Result<Option<PathBuf>, ExtensionError> {
        let folder = self.folder(build);
        if build.keep.is_empty() {
            if self.sys.metadata(&folder).map_err(machine)?.is_none() {
                place_folder(self.sys, &folder, |_| Ok::<(), urepo_sys::Error>(()))
                    .map_err(machine)?;
            }
            return Ok(Some(folder));
        }
        if self.holds(build)? {
            return Ok(Some(folder));
        }
        let Some(bucket) = self.bucket else {
            return Ok(None);
        };
        if !bucket::get(self.sys, bucket, &folder, &key(build)).await? {
            return Ok(None);
        }
        Ok(self.holds(build)?.then_some(folder))
    }

    /// The folder of `build`: the repository at its commit, from git, in
    /// `trees/<random>/<name of the folder of the repository>` of the cache,
    /// with the kept files of the build. It is `None` when the build is
    /// gone.
    async fn enter_build(&self, build: &Build) -> Result<Option<Entered>, ExtensionError> {
        let Some(files) = self.find(build).await? else {
            return Ok(None);
        };
        let folder = self
            .cache
            .join("trees")
            .join(format!("{:016x}", self.sys.random()));
        let named = folder.join(self.root.file_name().unwrap_or_default());
        let root = self
            .history
            .tree(&build.commit, &named)
            .await
            .map_err(|error| ExtensionError::new(error.message))?;
        let entered = Entered { root, folder };
        if let Err(error) = files::copy(self.sys, &files, &entered.root, &build.keep) {
            self.leave(&entered)?;
            return Err(machine(error));
        }
        Ok(Some(entered))
    }

    /// The files of `{context}` of `project`, from the root: the files that
    /// git tracks in the project and in each project that it needs, the
    /// root files of their workspaces, and the stub files of each other
    /// member of those workspaces. Then the files that `{context}` holds
    /// empty beside each stub.
    fn context_files(&self, project: &Project) -> (Vec<String>, Vec<String>) {
        let by_name = links::by_name(self.projects);
        let mut held: Vec<&Project> = links::needed(&by_name, project);
        held.push(project);
        let tracked: BTreeSet<&str> = self.tracked.iter().map(String::as_str).collect();
        let mut chosen: BTreeSet<String> = self
            .tracked
            .iter()
            .filter(|file| held.iter().any(|held| inside(file, &held.path)))
            .cloned()
            .collect();
        let mut empty: BTreeSet<String> = BTreeSet::new();
        for workspace in held.iter().map(|held| &held.workspace) {
            for file in &workspace.files {
                chosen.insert(join(&workspace.path, file));
            }
            let members = self.projects.iter().filter(|member| {
                member.workspace.path == workspace.path
                    && !held.iter().any(|held| held.name == member.name)
            });
            for member in members {
                for stub in &workspace.stub {
                    chosen.insert(join(&member.path, stub));
                }
                for file in &workspace.empty {
                    empty.insert(join(&member.path, file));
                }
            }
        }
        let chosen: Vec<String> = chosen
            .into_iter()
            .filter(|file| tracked.contains(file.as_str()))
            .collect();
        let empty = empty
            .into_iter()
            .filter(|file| {
                !chosen.contains(file) && output::check(&Against::default(), ".", file).is_ok()
            })
            .collect();
        (chosen, empty)
    }

    /// Places `{context}` of `project` in the cache, and returns its folder
    /// and its digest. Two projects with the same files share one folder.
    fn place_context(&self, project: &Project) -> Result<(PathBuf, String), ExtensionError> {
        let (chosen, empty) = self.context_files(project);
        let mut entries: Vec<(String, String)> = Vec::new();
        for file in &chosen {
            let found = content(self.sys, &self.root, Path::new(file)).map_err(machine)?;
            entries.push((file.clone(), found));
        }
        let digest = hash::json(&(entries, &empty));
        let folder = self.cache.join("contexts").join(&digest);
        if self.sys.metadata(&folder).map_err(machine)?.is_none() {
            let sys = self.sys;
            let root = &self.root;
            place_folder(sys, &folder, |folder| {
                fill_context(sys, root, folder, &chosen, &empty)
            })
            .map_err(machine)?;
        }
        Ok((folder, digest))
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

    fn files<'a>(
        &'a self,
        build: &'a Build,
    ) -> BoxFuture<'a, Result<Option<PathBuf>, ExtensionError>> {
        Box::pin(self.find(build))
    }

    /// The folder of `build`, without the dependencies of its project: the
    /// command line installs them.
    fn enter<'a>(
        &'a self,
        _project: &'a str,
        build: &'a Build,
    ) -> BoxFuture<'a, Result<Option<Entered>, ExtensionError>> {
        Box::pin(self.enter_build(build))
    }

    fn leave(&self, entered: &Entered) -> Result<(), ExtensionError> {
        if self
            .sys
            .metadata(&entered.folder)
            .map_err(machine)?
            .is_some()
        {
            self.sys.remove(&entered.folder).map_err(machine)?;
        }
        Ok(())
    }
}

/// Copies `chosen` from `root` to `folder`, and writes each of `empty` there
/// with no content.
fn fill_context(
    sys: &dyn Sys,
    root: &Path,
    folder: &Path,
    chosen: &[String],
    empty: &[String],
) -> urepo_sys::Result<()> {
    files::copy(sys, root, folder, chosen)?;
    if empty.is_empty() {
        return Ok(());
    }
    let nothing = partial(folder, sys.random());
    sys.write_new(&nothing, b"")?;
    let put = empty.iter().try_for_each(|file| {
        let put = Put::File {
            from: &nothing,
            mode: 0o644,
        };
        sys.put_below(folder, Path::new(file), put)
    });
    sys.remove(&nothing)?;
    put
}

/// What a digest reads of the file at `path` below `base`: the hash of its
/// bytes and its executable bit, or the target of a link, which is never
/// followed.
///
/// # Errors
///
/// When the file cannot be read, or it is a FIFO, a socket, or a device.
fn content(sys: &dyn Sys, base: &Path, path: &Path) -> urepo_sys::Result<String> {
    Ok(match sys.look_below(base, path)? {
        Some(Found::File { mode }) => {
            let mut hasher = blake3::Hasher::new();
            sys.read_below(base, path, &mut |piece| {
                hasher.update(piece);
            })?;
            format!("file {} {}", hasher.finalize().to_hex(), mode & 0o111 != 0)
        }
        Some(Found::Link { target }) => format!("link {}", target.display()),
        Some(Found::Other) => {
            return Err(urepo_sys::Error::File {
                action: "read",
                path: base.join(path),
                reason: "it is a FIFO, a socket, or a device, which urepo never opens".to_owned(),
            });
        }
        Some(Found::Folder { .. }) | None => "none".to_owned(),
    })
}

/// The name of `build` in the cache and in the bucket: the hash of the whole
/// build.
fn key(build: &Build) -> String {
    hash::json(build)
}

/// A file of the cache that cannot be read or written.
pub(crate) fn machine(error: urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "{error}\n  fix: give urepo the right to read and write ~/.urepo/cache"
    ))
}
