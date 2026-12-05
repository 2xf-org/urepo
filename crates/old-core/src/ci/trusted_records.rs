//! The store's trusted records for the tree of a commit: the gate *checks*.
//!
//! Every answer computes keys in the commit's own tree, with its own root
//! file, lock and extensions, and looks them up under `trusted` only: never
//! in the local store, so that *only tested commits* and *no local builds* hold. With
//! `UREPO_STORE_REMOTE=off` every answer is an error, since nothing is read.
//!
//! *Checks* asks for "every cached task". A task with `cache = false` has no
//! record by design, and one with `local = true` or `secrets` never reaches
//! the shared store, so neither can be required: the gate asks
//! for every cached task whose result is shared. Each task is keyed for the
//! platform of its runner, as `urepo ci jobs` keys it; a task that cannot
//! run there is left out.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use urepo_sys::Sys;

use crate::error::Error;
use crate::extension::ExtensionCatalog;
use crate::git::CommitTree;
use crate::graph::Graph;
use crate::model::{Commit, ProjectName, TaskAddress};
use crate::release::{Answer, ReleaseError, Trusted};
use crate::run::{self, Surveyed};
use crate::session::{Outside, Session};
use crate::store::{Records, Remote, Sharing};
use crate::tool::Toolbox;

/// [`Trusted`] over the remote store, for a reconciler running in the
/// checkout at `root`.
pub struct TrustedRecords<'call> {
    root: PathBuf,
    catalog: ExtensionCatalog<'call>,
    outside: Outside<'call>,
    /// The untested tasks of each project already computed, by commit.
    untested: Mutex<BTreeMap<Commit, Answers>>,
}

/// The untested tasks of each project at one commit, or `None` for a
/// project that the commit does not have.
type Answers = BTreeMap<ProjectName, Option<Vec<TaskAddress>>>;

/// A commit's workspace, loaded in its tree.
struct Loaded<'sys> {
    session: Session<'sys>,
    graph: Graph,
    /// The tools of the commit, which each task's key takes as the lock pins
    /// them for its platform.
    tools: Toolbox,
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
    /// `trusted` for the tree of `commit`. The answer for each other project
    /// that a release of `project` ships (see [`Graph::covered`]) is computed
    /// in the same tree and kept, since the gate asks for them next.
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
        self.untested_in(sys, project, commit)
            .await?
            .ok_or_else(|| {
                ReleaseError::Trusted {
                    reason: format!("commit {commit} has no project {project}"),
                }
                .into()
            })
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

    /// As [`untested`](Self::untested), with the error a release reads, and
    /// `None` when the commit has no project `project`.
    async fn untested_in(
        &self,
        sys: &dyn Sys,
        project: &ProjectName,
        commit: &Commit,
    ) -> Result<Option<Vec<TaskAddress>>, ReleaseError> {
        if let Some(known) = self.known(commit, project) {
            return Ok(known);
        }
        let computed = self
            .with_tree(sys, commit, async |tree| {
                self.compute_untested(sys, tree, project, commit).await
            })
            .await?;
        let found = computed.get(project).cloned().flatten();
        self.untested
            .lock()
            .expect("no thread panics while it holds the answers")
            .entry(commit.clone())
            .or_default()
            .extend(computed);
        Ok(found)
    }

    fn known(&self, commit: &Commit, project: &ProjectName) -> Option<Option<Vec<TaskAddress>>> {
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
    ) -> Result<Answers, ReleaseError> {
        let loaded = self.load(sys, tree, commit).await?;
        let graph = &loaded.graph;
        if graph.project(project).is_none() {
            return Ok(BTreeMap::from([(project.clone(), None)]));
        }
        let mut required: BTreeMap<ProjectName, Vec<TaskAddress>> = BTreeMap::new();
        for name in graph.covered(project) {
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
                            Some(Surveyed::Current { .. } | Surveyed::NotApplicable { .. })
                        )
                    })
                    .collect();
                (name, Some(missing))
            })
            .collect())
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
        let tools = session.toolbox().map_err(wrong)?.clone();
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
    /// The keys of `tasks` and of what they wait for, each for the platform
    /// of its runner, looked up under `trusted` only.
    async fn keys(
        &self,
        sys: &dyn Sys,
        commit: &Commit,
        tasks: &[TaskAddress],
    ) -> Result<BTreeMap<TaskAddress, Surveyed>, ReleaseError> {
        let objects = self.remote.objects();
        let registry = self
            .session
            .registry()
            .map_err(|error| ReleaseError::Trusted {
                reason: format!("the workspace at commit {commit}: {error}"),
            })?;
        run::ci_task_keys(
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
    ) -> Answer<'call, Option<bool>> {
        Box::pin(async move {
            Ok(self
                .untested_in(sys, project, commit)
                .await?
                .map(|untested| untested.is_empty()))
        })
    }
}
