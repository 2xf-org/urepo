//! The built-in `cargo` extension: workspace members, standalone crates,
//! path dependencies, and tasks from Cargo.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use urepo_old_core::config::TaskTable;
use urepo_old_core::extension::{
    DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ExtensionError, InputsAnswer,
    InputsRequest, Question, Reply, TasksAnswer, TasksRequest,
};
use urepo_old_core::model::{ExtensionName, Hash, TaskName, relative_path};
use urepo_sys::{Command, Error as SysError, Input, Output, Sys, Variables};

use crate::asking::{self, Asking, FileScope};

/// The cache of `cargo metadata` answers, relative to the workspace root.
const METADATA_CACHE: &str = ".urepo/local/cargo-metadata.json";

/// The files that every task of a Cargo project reads besides its own folder.
const SHARED_FILES: [(&str, FileScope); 4] = [
    ("Cargo.lock", FileScope::Ancestors),
    ("Cargo.toml", FileScope::StrictAncestors),
    ("rust-toolchain.toml", FileScope::Ancestors),
    (".cargo/config.toml", FileScope::Ancestors),
];

/// Detects Cargo workspaces and standalone crates anywhere in the repository,
/// and supplies `build`, `test`, `lint`, and `format`.
///
/// Every crate across every Cargo workspace or standalone `Cargo.toml` is a
/// project at its folder, and so is each workspace's root folder. A normal or
/// build `path` dependency pointing to another discovered crate is an edge,
/// even across separate Cargo workspaces and lockfiles, and the root depends
/// on every member. A development dependency is not an edge, because Cargo
/// allows dev-dependency cycles and the project graph must stay acyclic; the
/// root's edges to its members cover the files its tests read.
///
/// The four tasks belong to the root and run Cargo once over the whole
/// workspace, which builds the shared dependencies once and lets Cargo spread
/// the crates over the machine. A member has no inferred task. Rust itself
/// comes through rustup and `rust-toolchain.toml`, so the extension pins no
/// tool.
pub struct Cargo {
    name: ExtensionName,
    root: PathBuf,
    /// The `cargo metadata` answers read or asked in this process, by Cargo
    /// root folder.
    cached_metadata: Mutex<BTreeMap<String, CachedMetadata>>,
}

/// The output of `cargo metadata` for one Cargo root folder, with the hash of
/// each `Cargo.toml` of its crates and of its `Cargo.lock`. It is reused, in
/// this process and from `.urepo/local/cargo-metadata.json`, while every one
/// of them hashes the same.
#[derive(Clone, Serialize, Deserialize)]
struct CachedMetadata {
    manifests: Vec<(String, Option<Hash>)>,
    metadata: Metadata,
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

    /// Returns `cargo metadata` for `manifest_folder`, reusing the answer
    /// this process or `.urepo/local/cargo-metadata.json` holds while every
    /// manifest it tracks hashes the same. A fresh answer is written to the
    /// file.
    async fn cached_metadata(
        &self,
        asking: &Asking<'_>,
        manifest_folder: &str,
    ) -> Result<Metadata, ExtensionError> {
        let held = self.held_metadata().get(manifest_folder).cloned();
        if let Some(entry) = held
            && manifests_match(asking, &entry.manifests)?
        {
            return Ok(entry.metadata);
        }
        let mut stored = read_metadata_cache(asking);
        if let Some(entry) = stored.remove(manifest_folder)
            && manifests_match(asking, &entry.manifests)?
        {
            let metadata = entry.metadata.clone();
            self.held_metadata()
                .insert(manifest_folder.to_owned(), entry);
            return Ok(metadata);
        }
        let fresh = metadata(asking, manifest_folder).await?;
        let entry = CachedMetadata {
            manifests: tracked_manifests(asking, manifest_folder, &fresh)?,
            metadata: fresh.clone(),
        };
        stored.insert(manifest_folder.to_owned(), entry.clone());
        write_metadata_cache(asking, &stored)?;
        self.held_metadata()
            .insert(manifest_folder.to_owned(), entry);
        Ok(fresh)
    }

    fn held_metadata(&self) -> MutexGuard<'_, BTreeMap<String, CachedMetadata>> {
        self.cached_metadata
            .lock()
            .expect("the lock is held only to copy an answer, which cannot panic")
    }
}

/// The part of `cargo metadata --format-version 1 --no-deps` that urepo reads.
#[derive(Clone, Serialize, Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    workspace_members: Vec<String>,
    packages: Vec<CargoPackage>,
}

/// One crate of the metadata. Cargo calls it a package.
#[derive(Clone, Serialize, Deserialize)]
struct CargoPackage {
    id: String,
    manifest_path: PathBuf,
    dependencies: Vec<CargoDependency>,
}

/// One dependency entry emitted by `cargo metadata`.
#[derive(Clone, Serialize, Deserialize)]
struct CargoDependency {
    /// Set only for a dependency written with a `path`.
    path: Option<PathBuf>,
    /// `null` for a normal dependency, otherwise `dev` or `build`.
    kind: Option<String>,
}

/// The `[package]` and `[workspace]` tables of a Cargo manifest.
#[derive(Deserialize)]
struct Manifest {
    package: Option<ManifestPackage>,
    workspace: Option<ManifestWorkspace>,
}

/// The `[workspace]` table, read only for `default-members`.
#[derive(Deserialize)]
struct ManifestWorkspace {
    #[serde(rename = "default-members")]
    default_members: Option<IgnoredAny>,
}

/// Which crates of a Cargo workspace `cargo build`, `test` and `clippy` cover.
#[derive(Clone, Copy)]
enum Members {
    /// Every member: `--workspace`.
    All,
    /// The `default-members` of the root manifest, which Cargo takes
    /// without `--workspace`.
    Default,
}

/// The `[package]` table, read only for `workspace`: a member outside its
/// workspace's folder names the folder there.
#[derive(Deserialize)]
struct ManifestPackage {
    workspace: Option<IgnoredAny>,
}

impl Manifest {
    /// Whether the manifest's folder is a Cargo root: it holds a workspace,
    /// or it is a crate that names no workspace and has none above it.
    fn is_root(&self, asking: &Asking<'_>, project: &str) -> Result<bool, ExtensionError> {
        if self.workspace.is_some() {
            return Ok(true);
        }
        let Some(package) = &self.package else {
            return Ok(false);
        };
        Ok(package.workspace.is_none()
            && enclosing_cargo_root(asking, project)? == asking::normalize_folder(project))
    }
}

impl Extension for Cargo {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }

    fn discover<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call DiscoverRequest,
    ) -> Reply<'call, DiscoverAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Discover);
            discover(self, &asking, &request.folders).await.map(Some)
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
            let Some(manifest) = asking.toml::<Manifest>(&manifest)? else {
                return Ok(None);
            };
            let root = manifest.is_root(&asking, &request.project)?;
            let members = match &manifest.workspace {
                Some(ManifestWorkspace {
                    default_members: Some(_),
                }) => Members::Default,
                _ => Members::All,
            };
            Ok(root.then(|| TasksAnswer {
                tasks: tasks(members),
            }))
        })
    }

    /// The shared Cargo files of the project's folder and the folders above
    /// it. The members' own files come through the root's edges.
    fn inputs<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InputsRequest,
    ) -> Reply<'call, InputsAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Inputs);
            Ok(Some(InputsAnswer {
                files: asking.ancestor_files(&request.project, &SHARED_FILES),
                values: BTreeMap::new(),
                present: Vec::new(),
            }))
        })
    }
}

/// Discovers every Cargo workspace and standalone crate among `folders`.
async fn discover(
    cargo: &Cargo,
    asking: &Asking<'_>,
    folders: &[String],
) -> Result<DiscoverAnswer, ExtensionError> {
    let mut manifest_folders: Vec<String> = folders
        .iter()
        .filter(|folder| asking.is_file(&relative_path::join(folder, "Cargo.toml")))
        .cloned()
        .collect();
    if manifest_folders.is_empty() {
        return Ok(DiscoverAnswer::default());
    }
    asking::depth_sorted(&mut manifest_folders);

    let mut covered: BTreeSet<String> = BTreeSet::new();
    let mut discovered: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for manifest_folder in manifest_folders {
        if covered.contains(&manifest_folder) {
            continue;
        }
        let metadata = cargo.cached_metadata(asking, &manifest_folder).await?;
        let canonical_root = canonical_workspace_root(asking, &metadata, &manifest_folder)?;
        let found = crates(asking, &metadata, &canonical_root)?;
        for member in &found {
            covered.insert(member.normalized.clone());
        }
        // The root runs the tasks of every member, so it reads their files
        // and those of the crates they depend on through its edges.
        let members: Vec<String> = found
            .iter()
            .map(|member| member.normalized.clone())
            .filter(|folder| *folder != manifest_folder)
            .collect();
        discovered
            .entry(manifest_folder.clone())
            .or_default()
            .extend(members);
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
                .filter(|folder| *folder != manifest_folder)
                .collect();
            discovered
                .entry(member.normalized)
                .or_default()
                .extend(dep_folders);
        }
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
    Ok(DiscoverAnswer { projects })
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

/// The answers `.urepo/local/cargo-metadata.json` holds, by Cargo root
/// folder; none when the file is missing or unreadable, which only costs a
/// `cargo metadata`.
fn read_metadata_cache(asking: &Asking<'_>) -> BTreeMap<String, CachedMetadata> {
    asking
        .sys
        .read(&asking.root.join(METADATA_CACHE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Replaces `.urepo/local/cargo-metadata.json` with `answers`.
fn write_metadata_cache(
    asking: &Asking<'_>,
    answers: &BTreeMap<String, CachedMetadata>,
) -> Result<(), ExtensionError> {
    let bytes = serde_json::to_vec(answers).expect("the answers are JSON");
    urepo_sys::replace(asking.sys, &asking.root.join(METADATA_CACHE), &bytes)
        .map_err(|error| asking.failed(error))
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
    let mut folders = urepo_old_core::run::system_path(sys, operating_system);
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

/// Variables that change how Cargo builds but not what a task reports: the
/// tasks keep no outputs, so these reach Cargo without entering the key.
const AMBIENT: [&str; 6] = [
    "CARGO_BUILD_JOBS",
    "CARGO_INCREMENTAL",
    "CARGO_PROFILE_DEV_DEBUG",
    "CARGO_PROFILE_TEST_DEBUG",
    "CARGO_TARGET_DIR",
    "RUSTC_WRAPPER",
];

/// Variables that change what the compiler builds, so they are in the key.
const PASS: [&str; 2] = ["RUSTDOCFLAGS", "RUSTFLAGS"];

/// The four tasks of a Cargo workspace or standalone crate, each run once
/// over its `members`, which share one build of their dependencies.
/// `cargo fmt` takes no `default-members`, so it always checks every crate.
fn tasks(members: Members) -> BTreeMap<TaskName, TaskTable> {
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|name| name.parse().expect("a built-in variable name is valid"))
            .collect()
    };
    let task = |task: &str, run: &str, description: &str| {
        (
            task.parse().expect("a built-in task name is valid"),
            TaskTable {
                ambient: Some(names(&AMBIENT)),
                pass: Some(names(&PASS)),
                ..asking::default_task(run.to_owned(), description)
            },
        )
    };
    let (scope, crates, owners) = match members {
        Members::All => (" --workspace", "every crate", "every crate's"),
        Members::Default => ("", "the default members", "the default members'"),
    };
    BTreeMap::from([
        task(
            "build",
            &format!("cargo build{scope} --locked"),
            &format!("Compile {crates}"),
        ),
        task(
            "test",
            &format!("cargo test{scope} --locked"),
            &format!("Run {owners} tests"),
        ),
        task(
            "lint",
            &format!("cargo clippy{scope} --all-targets --locked -- -D warnings"),
            &format!("Check {crates} with Clippy, warnings as errors"),
        ),
        task(
            "format",
            "cargo fmt --all --check",
            "Check every crate's formatting",
        ),
    ])
}
