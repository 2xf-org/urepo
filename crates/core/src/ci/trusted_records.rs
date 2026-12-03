//! The store's trusted records for the tree of a commit: the gate *checks*,
//! `{image:NAME}` and a contract's compatible change.
//!
//! Every answer computes keys in the commit's own tree, with its own root
//! file, lock and extensions, and looks them up under `trusted` only: never
//! in the local store and never under a pull request's prefix, so that
//! *only tested commits* and *no local builds* hold. With
//! `UREPO_STORE_REMOTE=off` every answer is an error, since nothing is read.
//!
//! *Checks* asks for "every cached task". A task with `cache = false` has no
//! record by design, and one with `local = true` or `secrets` never reaches
//! the shared store, so neither can be required: the gate asks
//! for every cached task whose result is shared. A task's key is tried for
//! every platform it may run on, since a runner label does not say which
//! (see `platforms`); a task that can run on none is left out.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::slice;
use std::sync::Mutex;

use urepo_sys::Sys;

use crate::ci::jobs::peer_commit;
use crate::ci::jobs::platforms;
use crate::error::Error;
use crate::extension::ExtensionCatalog;
use crate::git::CommitTree;
use crate::graph::Graph;
use crate::model::{Commit, ImageName, ProjectName, TaskAddress};
use crate::release::{Answer, ReleaseError, Trusted};
use crate::run::{self, TaskKey};
use crate::session::{Outside, Session};
use crate::store::{Archive, Records, Remote, RemotePrefix, Sharing};
use crate::tool::Toolbox;

/// [`Trusted`] over the remote store, for a reconciler running in the
/// checkout at `root`.
pub struct TrustedRecords<'call> {
    root: PathBuf,
    catalog: ExtensionCatalog<'call>,
    outside: Outside<'call>,
    /// The untested tasks of each project already computed, by commit.
    untested: Mutex<BTreeMap<Commit, BTreeMap<ProjectName, Vec<TaskAddress>>>>,
}

/// A commit's workspace, loaded in its tree.
struct Loaded<'sys> {
    session: Session<'sys>,
    graph: Graph,
    /// A toolbox for each platform a task may run on.
    tools: Vec<Toolbox>,
    remote: Remote<'sys>,
}

impl<'call> TrustedRecords<'call> {
    /// The trusted records for the git repository that holds the workspace
    /// of `session`. A commit's tree is opened as a session of its own, with
    /// the same extensions and outside capabilities.
    ///
    /// # Errors
    ///
    /// When the session's configuration cannot be loaded.
    pub fn new(session: &Session<'call>) -> Result<Self, Error> {
        Ok(Self {
            root: session.configuration()?.folder.clone(),
            catalog: session.catalog(),
            outside: session.outside(),
            untested: Mutex::new(BTreeMap::new()),
        })
    }

    /// The cached, shared tasks of `project` that have no record under
    /// `trusted` for the tree of `commit`. The answer for each project
    /// `project` depends on is computed in the same tree and kept, since the
    /// gate asks for them next.
    ///
    /// # Errors
    ///
    /// When the tree cannot be checked out, the commit's workspace cannot be
    /// loaded or has no remote store, a key cannot be computed, or the store
    /// cannot be read.
    ///
    /// # Panics
    ///
    /// Never: the lock is held only to read or extend a map.
    pub async fn untested(
        &self,
        sys: &dyn Sys,
        project: &ProjectName,
        commit: &Commit,
    ) -> Result<Vec<TaskAddress>, Error> {
        Ok(self.untested_in(sys, project, commit).await?)
    }

    /// Opens the tree of `commit`, runs `read`, and closes the tree before
    /// returning the result.
    async fn with_tree<T>(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
        read: impl AsyncFnOnce(&CommitTree) -> Result<T, ReleaseError>,
    ) -> Result<T, ReleaseError> {
        let tree = CommitTree::open(sys, &self.root, commit)
            .await
            .map_err(ReleaseError::from_git_trusted)?;
        let answer = read(&tree).await;
        let closed = tree
            .close(sys, &self.root)
            .await
            .map_err(ReleaseError::from_git_trusted);
        let value = answer?;
        closed?;
        Ok(value)
    }

    /// As [`untested`](Self::untested), with the error a release reads.
    async fn untested_in(
        &self,
        sys: &dyn Sys,
        project: &ProjectName,
        commit: &Commit,
    ) -> Result<Vec<TaskAddress>, ReleaseError> {
        if let Some(known) = self.known(commit, project) {
            return Ok(known);
        }
        let computed = self
            .with_tree(sys, commit, async |tree| {
                self.compute_untested(sys, tree, project, commit).await
            })
            .await?;
        let found = computed.get(project).cloned().unwrap_or_default();
        self.untested
            .lock()
            .expect("no thread panics while it holds the answers")
            .entry(commit.clone())
            .or_default()
            .extend(computed);
        Ok(found)
    }

    fn known(&self, commit: &Commit, project: &ProjectName) -> Option<Vec<TaskAddress>> {
        self.untested
            .lock()
            .expect("no thread panics while it holds the answers")
            .get(commit)?
            .get(project)
            .cloned()
    }

    async fn compute_untested(
        &self,
        sys: &dyn Sys,
        tree: &CommitTree,
        project: &ProjectName,
        commit: &Commit,
    ) -> Result<BTreeMap<ProjectName, Vec<TaskAddress>>, ReleaseError> {
        let loaded = self.load(sys, tree, commit).await?;
        let graph = &loaded.graph;
        if graph.project(project).is_none() {
            return Err(ReleaseError::Trusted {
                reason: format!("commit {commit} has no project {project}"),
            });
        }
        let mut projects: Vec<&ProjectName> = vec![project];
        projects.extend(graph.dependencies(project));
        let mut required: BTreeMap<ProjectName, Vec<TaskAddress>> = BTreeMap::new();
        for name in projects {
            let tasks = graph
                .project(name)
                .map(|found| {
                    found
                        .tasks
                        .values()
                        .filter(|task| task.cache && Sharing::of(task) == Sharing::Shared)
                        .map(|task| TaskAddress {
                            project: name.clone(),
                            task: task.name.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            required.insert(name.clone(), tasks);
        }
        let every: Vec<TaskAddress> = required.values().flatten().cloned().collect();
        let keys = loaded.keys(sys, commit, &every).await?;
        Ok(required
            .into_iter()
            .map(|(name, tasks)| {
                let missing = tasks
                    .into_iter()
                    .filter(|task| {
                        !matches!(
                            keys.get(task),
                            Some(TaskKey::Recorded { .. } | TaskKey::NotApplicable { .. })
                        )
                    })
                    .collect();
                (name, missing)
            })
            .collect())
    }

    /// The digest the image task's trusted record holds: the first line of
    /// the one file of its outputs, which the extension that builds images
    /// names as it likes. An archive of more or fewer files is an error.
    async fn compute_digest(
        &self,
        sys: &dyn Sys,
        tree: &CommitTree,
        image: &ImageName,
        commit: &Commit,
    ) -> Result<Option<String>, ReleaseError> {
        let loaded = self.load(sys, tree, commit).await?;
        let Some(builder) = loaded.graph.image_task(image) else {
            return Ok(None);
        };
        let keys = loaded.keys(sys, commit, slice::from_ref(&builder)).await?;
        let Some(TaskKey::Recorded { record, .. }) = keys.get(&builder) else {
            return Ok(None);
        };
        let objects = loaded.remote.objects(RemotePrefix::Trusted);
        let records = Records::new(&objects);
        let unreadable = |error: String| ReleaseError::Trusted {
            reason: format!("the outputs of {builder} at commit {commit}: {error}"),
        };
        let Some(bytes) = records
            .blob(&record.outputs)
            .await
            .map_err(|error| unreadable(error.to_string()))?
        else {
            return Ok(None);
        };
        let files = Archive::unpack_verified(&bytes, record.outputs)
            .map_err(|error| unreadable(error.to_string()))?;
        let [file] = files.as_slice() else {
            return Err(unreadable(format!(
                "an image task declares one output, the file of the image's digest, and its \
                 archive holds {} files",
                files.len()
            )));
        };
        Ok(String::from_utf8_lossy(&file.bytes)
            .lines()
            .next()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned))
    }

    async fn compute_compatible(
        &self,
        sys: &dyn Sys,
        tree: &CommitTree,
        check: &TaskAddress,
        commit: &Commit,
        peer: &Commit,
    ) -> Result<bool, ReleaseError> {
        let loaded = self.load(sys, tree, commit).await?;
        if loaded.graph.task(check).is_none() {
            return Err(ReleaseError::Trusted {
                reason: format!("commit {commit} has no task {check}"),
            });
        }
        let with_peer = peer_commit::with_peer(sys, peer);
        let keys = loaded
            .keys(&with_peer, commit, slice::from_ref(check))
            .await?;
        Ok(matches!(keys.get(check), Some(TaskKey::Recorded { .. })))
    }

    /// Loads the workspace of `commit` from its tree.
    async fn load<'load>(
        &'load self,
        sys: &'load dyn Sys,
        tree: &CommitTree,
        commit: &Commit,
    ) -> Result<Loaded<'load>, ReleaseError> {
        let wrong = |error: Error| ReleaseError::Trusted {
            reason: format!("the workspace at commit {commit}: {error}"),
        };
        let session = Session::open(sys, &tree.workspace, self.catalog, self.outside);
        session.configuration().map_err(wrong)?;
        session.registry().map_err(wrong)?;
        let graph = session.graph().await.map_err(wrong)?.clone();
        let tools = platforms::toolboxes(session.toolbox().map_err(wrong)?);
        let Some(address) = &graph.workspace().store.remote else {
            return Err(ReleaseError::Trusted {
                reason: format!(
                    "the workspace at commit {commit} has no `remote` in [store], so nothing is recorded under trusted"
                ),
            });
        };
        if Remote::turned_off(sys).map_err(|error| wrong(error.into()))? {
            return Err(ReleaseError::Trusted {
                reason: format!(
                    "{} is `off`, so nothing recorded under trusted is read",
                    Remote::VARIABLE
                ),
            });
        }
        let remote = Remote::from_variables(sys, address).map_err(|error| wrong(error.into()))?;
        Ok(Loaded {
            session,
            graph,
            tools,
            remote,
        })
    }
}

impl Loaded<'_> {
    /// The keys of `tasks` and of what they wait for, looked up under
    /// `trusted` only, each tested when its key for any platform it may run
    /// on has a record (see `platforms`).
    async fn keys(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
        tasks: &[TaskAddress],
    ) -> Result<BTreeMap<TaskAddress, TaskKey>, ReleaseError> {
        let objects = self.remote.objects(RemotePrefix::Trusted);
        let registry = self
            .session
            .registry()
            .map_err(|error| ReleaseError::Trusted {
                reason: format!("the workspace at commit {commit}: {error}"),
            })?;
        run::task_keys_on_any_platform(
            sys,
            &self.graph,
            registry,
            &self.tools,
            Records::new(&objects),
            tasks,
        )
        .await
        .map_err(|error| ReleaseError::Trusted {
            reason: format!("the keys of commit {commit}: {error}"),
        })
    }
}

impl Trusted for TrustedRecords<'_> {
    fn tested<'call>(
        &'call self,
        sys: &'call dyn Sys,
        project: &'call ProjectName,
        commit: &'call Commit,
    ) -> Answer<'call, bool> {
        Box::pin(async move { Ok(self.untested_in(sys, project, commit).await?.is_empty()) })
    }

    fn image_digest<'call>(
        &'call self,
        sys: &'call dyn Sys,
        _project: &'call ProjectName,
        image: &'call ImageName,
        commit: &'call Commit,
    ) -> Answer<'call, Option<String>> {
        Box::pin(async move {
            self.with_tree(sys, commit, async |tree| {
                self.compute_digest(sys, tree, image, commit).await
            })
            .await
        })
    }

    fn compatible<'call>(
        &'call self,
        sys: &'call dyn Sys,
        check: &'call TaskAddress,
        commit: &'call Commit,
        peer: &'call Commit,
    ) -> Answer<'call, bool> {
        Box::pin(async move {
            self.with_tree(sys, commit, async |tree| {
                self.compute_compatible(sys, tree, check, commit, peer)
                    .await
            })
            .await
        })
    }
}
