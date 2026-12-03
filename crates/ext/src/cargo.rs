//! The built-in `cargo` extension: workspace members, standalone crates,
//! path dependencies, and tasks from Cargo.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use serde::de::IgnoredAny;
use urepo_core::config::TaskTable;
use urepo_core::extension::{
    DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ExtensionError, InputsAnswer,
    InputsRequest, MessageVersion, Question, Reply, TasksAnswer, TasksRequest,
};
use urepo_core::model::{ExtensionName, Hash, TaskName, relative_path};
use urepo_sys::{Command, Error as SysError, Input, Output, Sys, Variables};

use crate::asking::{self, Asking, FileScope};

/// Manifest file names watched for discovery cache invalidation.
const DETECT_FILES: [&str; 1] = ["Cargo.toml"];

/// The files that every task of a Cargo project reads besides its own folder.
const SHARED_FILES: [(&str, FileScope); 4] = [
    ("Cargo.lock", FileScope::Ancestors),
    ("Cargo.toml", FileScope::StrictAncestors),
    ("rust-toolchain.toml", FileScope::Ancestors),
    (".cargo/config.toml", FileScope::Ancestors),
];

/// The tasks that compile a crate's tests, and so read its development
/// dependencies.
const WITH_DEV_DEPENDENCIES: [&str; 2] = ["test", "lint"];

/// Detects Cargo workspaces and standalone crates anywhere in the repository,
/// and supplies `build`, `test`, `lint`, and `format`.
///
/// Every crate across every Cargo workspace or standalone `Cargo.toml` is a
/// project at its folder, and any normal or build `path` dependency pointing
/// to another discovered crate is an edge, even across separate Cargo
/// workspaces and lockfiles. A development dependency is not an edge, because
/// Cargo allows dev-dependency cycles and the project graph must stay acyclic;
/// instead, `inputs` for `test` and `lint` adds the files of each crate that
/// is a development dependency together with its transitive non-dev path
/// dependencies. Rust itself comes through rustup and `rust-toolchain.toml`,
/// so the extension pins no tool.
pub struct Cargo {
    name: ExtensionName,
    root: PathBuf,
    /// Last `cargo metadata` answer per Cargo root folder together with the
    /// manifest hashes that produced it, so repeated `test` and `lint` key
    /// computations avoid spawning `cargo metadata` per task.
    cached_metadata: Mutex<BTreeMap<(PathBuf, String), CachedMetadata>>,
}

/// Cached output of `cargo metadata` paired with the content hashes of the
/// manifests it depended on.
struct CachedMetadata {
    manifests: Vec<(String, Option<Hash>)>,
    metadata: Metadata,
    /// Whether the manifests were compared since the last `recheck`.
    checked: bool,
}

impl Cargo {
    /// The extension for the workspace at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            name: asking::name("cargo"),
            root: root.to_path_buf(),
            cached_metadata: Mutex::new(BTreeMap::new()),
        }
    }

    fn asking<'call>(&'call self, sys: &'call dyn Sys, question: Question) -> Asking<'call> {
        Asking {
            extension: &self.name,
            question,
            sys,
            root: &self.root,
        }
    }

    /// Returns `cargo metadata` for `manifest_folder`, reusing the cached
    /// value while every tracked manifest still hashes identically. The
    /// manifests are compared once after each `recheck`.
    async fn cached_metadata(
        &self,
        asking: &Asking<'_>,
        manifest_folder: &str,
    ) -> Result<Metadata, ExtensionError> {
        let key = (asking.root.to_path_buf(), manifest_folder.to_owned());
        {
            let mut guard = self
                .cached_metadata
                .lock()
                .expect("cargo metadata cache lock cannot be poisoned");
            if let Some(entry) = guard.get_mut(&key)
                && (entry.checked || manifests_match(asking, &entry.manifests)?)
            {
                entry.checked = true;
                return Ok(entry.metadata.clone());
            }
        }
        let fresh = metadata(asking, manifest_folder).await?;
        let manifests = tracked_manifests(asking, manifest_folder, &fresh)?;
        let mut guard = self
            .cached_metadata
            .lock()
            .expect("cargo metadata cache lock cannot be poisoned");
        guard.insert(
            key,
            CachedMetadata {
                manifests,
                metadata: fresh.clone(),
                checked: true,
            },
        );
        Ok(fresh)
    }
}

/// The part of `cargo metadata --format-version 1 --no-deps` that urepo reads.
#[derive(Clone, Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    workspace_members: Vec<String>,
    packages: Vec<CargoPackage>,
}

/// One crate of the metadata. Cargo calls it a package.
#[derive(Clone, Deserialize)]
struct CargoPackage {
    id: String,
    manifest_path: PathBuf,
    dependencies: Vec<CargoDependency>,
}

/// One dependency entry emitted by `cargo metadata`.
#[derive(Clone, Deserialize)]
struct CargoDependency {
    /// Set only for a dependency written with a `path`.
    path: Option<PathBuf>,
    /// `null` for a normal dependency, otherwise `dev` or `build`.
    kind: Option<String>,
}

/// The `[package]`, `[workspace]`, and development-dependency tables of a
/// Cargo manifest.
#[derive(Deserialize)]
struct Manifest {
    package: Option<ManifestPackage>,
    workspace: Option<IgnoredAny>,
    #[serde(rename = "dev-dependencies")]
    dev_dependencies: Option<BTreeMap<String, DependencySpec>>,
    target: Option<BTreeMap<String, TargetTable>>,
}

/// A `[target.<cfg>]` table of a manifest.
#[derive(Deserialize)]
struct TargetTable {
    #[serde(rename = "dev-dependencies")]
    dev_dependencies: Option<BTreeMap<String, DependencySpec>>,
}

/// One entry in a `[dev-dependencies]` table.
#[derive(Deserialize)]
#[serde(untagged)]
enum DependencySpec {
    Table {
        path: Option<IgnoredAny>,
        workspace: Option<IgnoredAny>,
    },
    Other(IgnoredAny),
}

impl DependencySpec {
    const fn may_be_member(&self) -> bool {
        matches!(
            self,
            Self::Table { path: Some(_), .. }
                | Self::Table {
                    workspace: Some(_),
                    ..
                }
        )
    }
}

impl Manifest {
    /// Whether a development dependency is written with a `path` or taken
    /// from the workspace, and so may resolve inside the repository: only
    /// then is `cargo metadata` worth asking.
    fn may_have_member_dev_dependencies(&self) -> bool {
        let targets = self.target.iter().flat_map(BTreeMap::values);
        self.dev_dependencies
            .iter()
            .chain(targets.filter_map(|target| target.dev_dependencies.as_ref()))
            .flat_map(BTreeMap::values)
            .any(DependencySpec::may_be_member)
    }
}

/// The `[package]` name read from a crate manifest.
#[derive(Deserialize)]
struct ManifestPackage {
    name: String,
}

/// Selects whether to follow development or normal/build Cargo dependencies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DependencyFilter {
    Development,
    NonDevelopment,
}

impl Extension for Cargo {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }

    fn detect_files(&self) -> &[&str] {
        &DETECT_FILES
    }

    fn recheck(&self) {
        let mut guard = self
            .cached_metadata
            .lock()
            .expect("cargo metadata cache lock cannot be poisoned");
        for entry in guard.values_mut() {
            entry.checked = false;
        }
    }

    fn discover<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call DiscoverRequest,
    ) -> Reply<'call, DiscoverAnswer> {
        Box::pin(async move {
            let asking = Asking {
                root: Path::new(&request.root),
                ..self.asking(sys, Question::Discover)
            };
            discover(self, &asking).await.map(Some)
        })
    }

    fn tasks<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Tasks);
            let manifest = relative_path::join(&request.project, "Cargo.toml");
            let Some(Manifest {
                package: Some(package),
                ..
            }) = asking.toml(&manifest)?
            else {
                return Ok(None);
            };
            Ok(Some(TasksAnswer {
                v: MessageVersion,
                tasks: tasks(&package.name),
            }))
        })
    }

    /// The enclosing shared Cargo files, and for `test` and `lint` the folder
    /// of every crate in the workspace that is a development dependency of
    /// the crate, together with the crates those depend on. urepo takes the
    /// files of each folder's tree, so a file added to one stales the task.
    fn inputs<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InputsRequest,
    ) -> Reply<'call, InputsAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Inputs);
            let mut files = asking.ancestor_files(&request.project, &SHARED_FILES);
            if WITH_DEV_DEPENDENCIES.contains(&request.task.task.as_str()) {
                files.extend(dev_folders(self, &asking, &request.project).await?);
            }
            Ok(Some(InputsAnswer {
                v: MessageVersion,
                files,
                values: BTreeMap::new(),
                present: Vec::new(),
            }))
        })
    }
}

/// Discovers every Cargo workspace and standalone crate under `asking.root`.
async fn discover(cargo: &Cargo, asking: &Asking<'_>) -> Result<DiscoverAnswer, ExtensionError> {
    let tree = asking.walk_folders()?;
    let mut manifest_folders: Vec<String> = tree
        .folders
        .iter()
        .filter(|folder| asking.is_file(&relative_path::join(folder, "Cargo.toml")))
        .cloned()
        .collect();
    if manifest_folders.is_empty() {
        let mut read = vec!["Cargo.toml".to_owned()];
        read.extend(tree.ignore_files);
        return Ok(asking::empty_discover(read));
    }
    asking::depth_sorted(&mut manifest_folders);

    let mut covered: BTreeSet<String> = BTreeSet::new();
    let mut read: Vec<String> = Vec::new();
    let mut read_seen: BTreeSet<String> = BTreeSet::new();
    let mut push_read = |path: String| {
        if read_seen.insert(path.clone()) {
            read.push(path);
        }
    };
    let mut discovered: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for manifest_folder in manifest_folders {
        if covered.contains(&manifest_folder) {
            continue;
        }
        let metadata = cargo.cached_metadata(asking, &manifest_folder).await?;
        let canonical_root = canonical_workspace_root(asking, &metadata, &manifest_folder)?;
        let found = crates(asking, &metadata, &canonical_root)?;
        push_read(relative_path::join(&manifest_folder, "Cargo.toml"));
        for member in &found {
            covered.insert(member.normalized.clone());
            push_read(member.manifest.clone());
        }
        let lock = relative_path::join(&manifest_folder, "Cargo.lock");
        if asking.is_file(&lock) {
            push_read(lock);
        }
        for member in found {
            let dep_folders: Vec<String> = member
                .package
                .dependencies
                .iter()
                .filter(|dependency| dependency.kind.as_deref() != Some("dev"))
                .filter_map(|dependency| {
                    let path = dependency.path.as_deref()?;
                    relative_folder_in_root(path, &canonical_root)
                })
                .collect();
            discovered
                .entry(member.normalized)
                .or_default()
                .extend(dep_folders);
        }
    }
    for ignore_file in tree.ignore_files {
        push_read(ignore_file);
    }

    let known: BTreeSet<&str> = discovered.keys().map(String::as_str).collect();
    let projects: Vec<DiscoveredProject> = discovered
        .iter()
        .map(|(folder, deps)| {
            let depends: BTreeSet<String> = deps
                .iter()
                .filter(|dep| *dep != folder && known.contains(dep.as_str()))
                .map(|dep| relative_path::shown(dep).to_owned())
                .collect();
            DiscoveredProject {
                path: relative_path::shown(folder).to_owned(),
                depends: depends.into_iter().collect(),
                after: Vec::new(),
            }
        })
        .collect();
    Ok(DiscoverAnswer {
        v: MessageVersion,
        read,
        projects,
    })
}

/// Computes the canonical path corresponding to the urepo workspace root
/// from `metadata.workspace_root` and `manifest_folder`.
///
/// Using `metadata.workspace_root` rather than `asking.root` directly handles
/// symlinked workspace paths (such as `/var` -> `/private/var` on macOS).
fn canonical_workspace_root(
    asking: &Asking<'_>,
    metadata: &Metadata,
    manifest_folder: &str,
) -> Result<PathBuf, ExtensionError> {
    let mut root = metadata.workspace_root.clone();
    if manifest_folder.is_empty() {
        return Ok(root);
    }
    for _ in manifest_folder.split('/') {
        if !root.pop() {
            return Err(asking.failed(format!(
                "{} is outside the workspace root {}",
                metadata.workspace_root.display(),
                asking.root.display()
            )));
        }
    }
    Ok(root)
}

/// Converts an absolute path inside `canonical_root` into a normalized
/// workspace-relative folder (`""` for the root), or `None` when outside it.
fn relative_folder_in_root(path: &Path, canonical_root: &Path) -> Option<String> {
    let stripped = path.strip_prefix(canonical_root).ok()?;
    let slashed = relative_path::slashed(stripped);
    Some(asking::normalize_folder(&slashed).to_owned())
}

/// Computes the BLAKE3 hash of `relative` under `asking.root`, or `None` when
/// the file does not exist.
fn manifest_hash(asking: &Asking<'_>, relative: &str) -> Result<Option<Hash>, ExtensionError> {
    match asking.sys.read(&asking.root.join(relative)) {
        Ok(bytes) => Ok(Some(Hash::of(&bytes))),
        Err(SysError::NotFound { .. }) => Ok(None),
        Err(error) => Err(asking.failed(error)),
    }
}

/// Checks whether every tracked manifest still has its cached hash.
fn manifests_match(
    asking: &Asking<'_>,
    manifests: &[(String, Option<Hash>)],
) -> Result<bool, ExtensionError> {
    for (path, expected) in manifests {
        if manifest_hash(asking, path)? != *expected {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Records the content hashes of the Cargo root manifest, lock file, and
/// every workspace member manifest reported by `metadata`.
fn tracked_manifests(
    asking: &Asking<'_>,
    manifest_folder: &str,
    metadata: &Metadata,
) -> Result<Vec<(String, Option<Hash>)>, ExtensionError> {
    let mut paths = BTreeSet::from([
        relative_path::join(manifest_folder, "Cargo.toml"),
        relative_path::join(manifest_folder, "Cargo.lock"),
    ]);
    if let Ok(canonical_root) = canonical_workspace_root(asking, metadata, manifest_folder)
        && let Ok(found) = crates(asking, metadata, &canonical_root)
    {
        paths.extend(found.into_iter().map(|member| member.manifest));
    }
    paths
        .into_iter()
        .map(|path| Ok((path.clone(), manifest_hash(asking, &path)?)))
        .collect()
}

/// What `cargo metadata --format-version 1 --no-deps` says of the Cargo
/// workspace or crate rooted at `manifest_folder`.
async fn metadata(asking: &Asking<'_>, manifest_folder: &str) -> Result<Metadata, ExtensionError> {
    let folder = if manifest_folder.is_empty() {
        asking.root.to_path_buf()
    } else {
        asking.root.join(manifest_folder)
    };
    let command = Command {
        program: "cargo".to_owned(),
        arguments: ["metadata", "--format-version", "1", "--no-deps"]
            .map(str::to_owned)
            .to_vec(),
        folder,
        variables: metadata_variables(asking.sys).into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let finished = asking.run(command).await?;
    if let Some(failure) = finished.failure {
        return Err(asking.failed(failure));
    }
    serde_json::from_slice(&finished.stdout).map_err(|error| {
        asking.failed(format!(
            "cargo metadata printed what urepo cannot read: {error}"
        ))
    })
}

/// Finds the enclosing Cargo workspace root for `project`, or `project`
/// itself when no ancestor manifest defines a `[workspace]` table.
fn enclosing_cargo_root(asking: &Asking<'_>, project: &str) -> Result<String, ExtensionError> {
    let normalized = asking::normalize_folder(project);
    for ancestor in asking::ancestors(normalized) {
        let path = relative_path::join(&ancestor, "Cargo.toml");
        if let Some(manifest) = asking.toml::<Manifest>(&path)?
            && manifest.workspace.is_some()
        {
            return Ok(ancestor);
        }
    }
    Ok(normalized.to_owned())
}

/// The folders of the crates whose files the tests of the crate at `project`
/// read but its project's edges leave out: each local path crate that is a
/// development dependency of it, and each crate those depend on, normally or
/// to build, transitively. The crate's own folder is left out. A crate whose
/// manifest names no development dependency by path or from the workspace
/// needs no `cargo metadata`.
async fn dev_folders(
    cargo: &Cargo,
    asking: &Asking<'_>,
    project: &str,
) -> Result<Vec<String>, ExtensionError> {
    let manifest: Option<Manifest> = asking.toml(&relative_path::join(project, "Cargo.toml"))?;
    if !manifest.is_some_and(|manifest| manifest.may_have_member_dev_dependencies()) {
        return Ok(Vec::new());
    }
    let cargo_root = enclosing_cargo_root(asking, project)?;
    let metadata = cargo.cached_metadata(asking, &cargo_root).await?;
    let canonical_root = canonical_workspace_root(asking, &metadata, &cargo_root)?;
    let crates = crates(asking, &metadata, &canonical_root)?;
    let by_path: BTreeMap<&str, &Member<'_>> = crates
        .iter()
        .map(|member| (member.normalized.as_str(), member))
        .collect();
    let start_normalized = asking::normalize_folder(project);
    let Some(start) = by_path.get(start_normalized).copied() else {
        return Ok(Vec::new());
    };
    let deps_of = |member: &Member<'_>, filter: DependencyFilter| -> Vec<String> {
        let want_dev = filter == DependencyFilter::Development;
        member
            .package
            .dependencies
            .iter()
            .filter(|dependency| (dependency.kind.as_deref() == Some("dev")) == want_dev)
            .filter_map(|dependency| {
                let path = dependency.path.as_deref()?;
                relative_folder_in_root(path, &canonical_root)
            })
            .collect()
    };
    let mut pending = deps_of(start, DependencyFilter::Development);
    let mut found: BTreeSet<String> = BTreeSet::new();
    while let Some(folder) = pending.pop() {
        if folder == start.normalized || !found.insert(folder.clone()) {
            continue;
        }
        if let Some(member) = by_path.get(folder.as_str()) {
            pending.extend(deps_of(member, DependencyFilter::NonDevelopment));
        }
    }
    Ok(found
        .into_iter()
        .map(|folder| relative_path::shown(&folder).to_owned())
        .collect())
}

/// The members of the Cargo workspace in `metadata`, each at its folder
/// relative to `canonical_root`.
fn crates<'metadata>(
    asking: &Asking<'_>,
    metadata: &'metadata Metadata,
    canonical_root: &Path,
) -> Result<Vec<Member<'metadata>>, ExtensionError> {
    let in_workspace: BTreeSet<&str> = metadata
        .workspace_members
        .iter()
        .map(String::as_str)
        .collect();
    let mut crates = Vec::new();
    for package in &metadata.packages {
        if !in_workspace.contains(package.id.as_str()) {
            continue;
        }
        let outside = || {
            asking.failed(format!(
                "{} is outside the workspace root {}",
                package.manifest_path.display(),
                canonical_root.display()
            ))
        };
        let manifest = package
            .manifest_path
            .strip_prefix(canonical_root)
            .map_err(|_| outside())?;
        let relative = relative_path::slashed(manifest.parent().unwrap_or(Path::new("")));
        let normalized = asking::normalize_folder(&relative).to_owned();
        crates.push(Member {
            normalized,
            manifest: relative_path::slashed(manifest),
            package,
        });
    }
    Ok(crates)
}

/// The variables of `cargo metadata`: the recorded ones, with the folders a
/// task's `PATH` has after its tools (rustup's `bin` folder, then the
/// system's) ahead of the caller's `PATH`, so discovery finds the `cargo`
/// that tasks run before a shim the caller puts first, and still finds a
/// `cargo` that only the caller's `PATH` has.
fn metadata_variables(sys: &dyn Sys) -> Variables {
    let operating_system = sys.platform().operating_system;
    let mut folders = urepo_core::run::system_path(sys, operating_system);
    if let Some(caller) = sys.variable("PATH") {
        folders.extend(
            caller
                .split(operating_system.path_separator())
                .filter(|folder| !folder.is_empty())
                .map(PathBuf::from),
        );
    }
    asking::recorded(sys).with("PATH", operating_system.join_paths(&folders))
}

/// A member of a Cargo workspace, where it is and what it declares.
struct Member<'metadata> {
    /// The folder relative to the urepo workspace root (`""` for the root).
    normalized: String,
    /// The manifest path relative to the urepo workspace root.
    manifest: String,
    package: &'metadata CargoPackage,
}

/// The four tasks of the crate named `name`.
fn tasks(name: &str) -> BTreeMap<TaskName, TaskTable> {
    let task = |task: &str, run: String, description: &str| {
        (
            task.parse().expect("a built-in task name is valid"),
            asking::default_task(run, description),
        )
    };
    BTreeMap::from([
        task(
            "build",
            format!("cargo build -p {name} --locked"),
            "Compile the crate",
        ),
        task(
            "test",
            format!("cargo test -p {name} --locked"),
            "Run the crate's tests",
        ),
        task(
            "lint",
            format!("cargo clippy -p {name} --all-targets --locked -- -D warnings"),
            "Check the crate with Clippy, warnings as errors",
        ),
        task(
            "format",
            format!("cargo fmt -p {name} --check"),
            "Check the crate's formatting",
        ),
    ])
}
