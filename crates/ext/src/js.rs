//! The built-in `js` extension: JavaScript and TypeScript workspaces,
//! standalone projects, package manager auto-detection (`npm`, `pnpm`,
//! `yarn`, `bun`), dependency edges, local install tasks, output inference,
//! and script tasks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use urepo_core::config::TaskTable;
use urepo_core::extension::{
    DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ExtensionError, InputsAnswer,
    InputsRequest, MessageVersion, ProjectTask, Question, Reply, TasksAnswer, TasksRequest,
};
use urepo_core::model::{ExtensionName, Pattern, TaskName, TaskReference, relative_path};
use urepo_sys::Sys;

use crate::asking::{self, Asking, FileScope};

/// Manifest file names watched for discovery cache invalidation.
const DETECT_FILES: [&str; 2] = ["package.json", "pnpm-workspace.yaml"];

/// Lockfiles probed to detect package managers and invalidate discovery cache
/// when a repository switches or adds a lockfile.
const LOCKFILES: [&str; 5] = [
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
];

/// Enclosing lockfiles and workspace manifests hashed into every script task
/// key.
const SHARED_FILES: [(&str, FileScope); 7] = [
    ("package-lock.json", FileScope::Ancestors),
    ("pnpm-lock.yaml", FileScope::Ancestors),
    ("yarn.lock", FileScope::Ancestors),
    ("bun.lock", FileScope::Ancestors),
    ("bun.lockb", FileScope::Ancestors),
    ("pnpm-workspace.yaml", FileScope::Ancestors),
    ("package.json", FileScope::StrictAncestors),
];

/// Source and metadata directories that are never treated as inferred build
/// outputs.
const NON_OUTPUT_DIRS: [&str; 12] = [
    "src",
    "source",
    "test",
    "tests",
    "__tests__",
    "spec",
    "scripts",
    "docs",
    "examples",
    "node_modules",
    ".git",
    ".urepo",
];

/// Dot-prefixed framework output directories that are valid inferred build
/// outputs.
const DOT_OUTPUT_DIRS: [&str; 4] = [".next", ".nuxt", ".output", ".svelte-kit"];

/// Detects JavaScript and TypeScript workspaces and standalone projects
/// anywhere in the repository, auto-detects the package manager (`npm`,
/// `pnpm`, `yarn`, or `bun`) per workspace or project, and supplies install
/// and script tasks.
///
/// Any folder with `pnpm-workspace.yaml` or `package.json` `workspaces`
/// expands its members relative to that folder. Any standalone `package.json`
/// outside a workspace with a `name`, `scripts`, or dependencies becomes a
/// project. Edges come from sibling workspace package names and relative path
/// specifiers (`file:`, `link:`, `portal:`, or relative `workspace:`) across
/// any discovered projects.
///
/// Each workspace root or standalone project with dependencies or a lockfile
/// gets a local-only `install` task that runs before script tasks and checks
/// `node_modules` on disk. Build and verification scripts wait on `^build`,
/// and `build`, `compile` and `bundle` scripts infer `outputs` from
/// `package.json` artifact fields (`main`, `module`, `types`, `typings`,
/// `exports`, `files`, `bin`); a `build-*` script, or a build script with no
/// inferable outputs, defaults to `cache = false` until a project file extends
/// it with `outputs`.
pub struct Js {
    name: ExtensionName,
    root: PathBuf,
}

impl Js {
    /// The extension for the workspace at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            name: asking::name("js"),
            root: root.to_path_buf(),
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
}

/// Supported JavaScript package managers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PackageManager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl PackageManager {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        }
    }

    fn parse_field(text: &str) -> Option<Self> {
        let name = text.split('@').next()?.trim();
        match name {
            "npm" => Some(Self::Npm),
            "pnpm" => Some(Self::Pnpm),
            "yarn" => Some(Self::Yarn),
            "bun" => Some(Self::Bun),
            _ => None,
        }
    }

    fn run_script(self, script: &str) -> String {
        format!("{} run {script}", self.as_str())
    }

    const fn install_command(self, has_lockfile: bool) -> &'static str {
        match (self, has_lockfile) {
            (Self::Npm, true) => "npm ci",
            (Self::Npm, false) => "npm install",
            (Self::Pnpm, true) => "pnpm install --frozen-lockfile",
            (Self::Pnpm, false) => "pnpm install",
            (Self::Yarn, true) => "yarn install --immutable",
            (Self::Yarn, false) => "yarn install",
            (Self::Bun, true) => "bun install --frozen-lockfile",
            (Self::Bun, false) => "bun install",
        }
    }

    fn has_lockfile(self, asking: &Asking<'_>, folder: &str) -> bool {
        let candidates: &[&str] = match self {
            Self::Npm => &["package-lock.json"],
            Self::Pnpm => &["pnpm-lock.yaml"],
            Self::Yarn => &["yarn.lock"],
            Self::Bun => &["bun.lock", "bun.lockb"],
        };
        candidates
            .iter()
            .any(|lock| asking.is_file(&relative_path::join(folder, lock)))
    }
}

/// The parts of a `package.json` that urepo reads.
#[derive(Default, Deserialize)]
struct PackageJson {
    name: Option<String>,
    #[serde(rename = "packageManager")]
    package_manager: Option<String>,
    workspaces: Option<Workspaces>,
    #[serde(default)]
    scripts: BTreeMap<String, String>,
    #[serde(default)]
    dependencies: BTreeMap<String, Value>,
    #[serde(default, rename = "devDependencies")]
    dev_dependencies: BTreeMap<String, Value>,
    #[serde(default, rename = "optionalDependencies")]
    optional_dependencies: BTreeMap<String, Value>,
    main: Option<String>,
    module: Option<String>,
    types: Option<String>,
    typings: Option<String>,
    exports: Option<Value>,
    files: Option<Vec<String>>,
    bin: Option<Value>,
}

impl PackageJson {
    fn has_dependencies(&self) -> bool {
        !self.dependencies.is_empty()
            || !self.dev_dependencies.is_empty()
            || !self.optional_dependencies.is_empty()
    }

    fn is_standalone_project(&self) -> bool {
        self.name.is_some() || !self.scripts.is_empty() || self.has_dependencies()
    }

    fn all_dependencies(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.dependencies
            .iter()
            .chain(&self.dev_dependencies)
            .chain(&self.optional_dependencies)
    }
}

/// `workspaces`: a list of globs, or an object with the list in `packages`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Workspaces {
    List(Vec<String>),
    Object { packages: Vec<String> },
}

impl Workspaces {
    fn globs(&self) -> &[String] {
        match self {
            Self::List(globs) | Self::Object { packages: globs } => globs,
        }
    }
}

/// One discovered JavaScript project before edge resolution.
struct FoundProject {
    /// Normalized workspace-relative folder (`""` for the root).
    folder: String,
    /// Enclosing JS workspace root folder (`""` for root), or `None` when
    /// standalone.
    workspace: Option<String>,
    /// Whether this project is a workspace member waiting on its workspace
    /// root's `install` task.
    waits_for_install: Option<String>,
    package: Option<PackageJson>,
}

/// Describes whether a project is a JS workspace root, a member of one, or
/// standalone.
enum ProjectRole {
    /// Root of a JS workspace (at `folder`) with its matched member folders.
    WorkspaceRoot { members: Vec<String> },
    /// Member of an enclosing JS workspace.
    WorkspaceMember,
    /// Standalone project outside any JS workspace.
    Standalone,
}

impl Extension for Js {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        1
    }

    fn detect_files(&self) -> &[&str] {
        &DETECT_FILES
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
            discover(&asking).map(Some)
        })
    }

    fn tasks<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Tasks);
            let folder = asking::normalize_folder(&request.project);
            let manifest = relative_path::join(folder, "package.json");
            let package = asking.json::<PackageJson>(&manifest)?;
            let role = project_role(&asking, folder)?;
            if package.is_none() && !matches!(role, ProjectRole::WorkspaceRoot { .. }) {
                return Ok(None);
            }
            let manager = detect_package_manager(&asking, folder)?;
            let (owns_install, has_lockfile) = match &role {
                ProjectRole::WorkspaceRoot { members } => {
                    let has_lock = any_lockfile(&asking, folder);
                    let has_dependencies =
                        package.as_ref().is_some_and(PackageJson::has_dependencies)
                            || any_member_has_dependencies(&asking, members)?;
                    (
                        has_dependencies || has_lock,
                        manager.has_lockfile(&asking, folder),
                    )
                }
                ProjectRole::WorkspaceMember => (false, false),
                ProjectRole::Standalone => {
                    let has_lock = any_lockfile(&asking, folder);
                    let has_dependencies =
                        package.as_ref().is_some_and(PackageJson::has_dependencies);
                    (
                        has_dependencies || has_lock,
                        manager.has_lockfile(&asking, folder),
                    )
                }
            };
            let tasks = build_tasks(package.as_ref(), manager, owns_install, has_lockfile)
                .map_err(|reason| asking.failed(format!("{manifest}: {reason}")))?;
            Ok(Some(TasksAnswer {
                v: MessageVersion,
                tasks,
            }))
        })
    }

    fn inputs<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InputsRequest,
    ) -> Reply<'call, InputsAnswer> {
        Box::pin(async move {
            let asking = self.asking(sys, Question::Inputs);
            let folder = asking::normalize_folder(&request.project);
            if request.task.task.as_str() == "install" {
                return install_inputs(&asking, folder).map(Some);
            }
            let files = asking.ancestor_files(folder, &SHARED_FILES);
            Ok(Some(InputsAnswer {
                v: MessageVersion,
                files,
                values: BTreeMap::new(),
                present: Vec::new(),
            }))
        })
    }
}

/// Computes `inputs` for an inferred `install` task at `folder`: its manifest,
/// workspace config, lockfile, member manifests (when a workspace root),
/// absolute install folder (so separate worktrees do not collide in the local
/// store), and `node_modules` as a required on-disk path when dependencies are
/// declared.
fn install_inputs(asking: &Asking<'_>, folder: &str) -> Result<InputsAnswer, ExtensionError> {
    let mut files = Vec::new();
    let mut push = |path: String| {
        if asking.is_file(&path) && !files.contains(&path) {
            files.push(path);
        }
    };
    push(relative_path::join(folder, "package.json"));
    push(relative_path::join(folder, "pnpm-workspace.yaml"));
    for lock in LOCKFILES {
        push(relative_path::join(folder, lock));
    }

    let manifest = relative_path::join(folder, "package.json");
    let package = asking.json::<PackageJson>(&manifest)?;
    let mut has_dependencies = package.as_ref().is_some_and(PackageJson::has_dependencies);
    if let ProjectRole::WorkspaceRoot { members } = project_role(asking, folder)? {
        for member in &members {
            let member_manifest = relative_path::join(member, "package.json");
            if let Some(member_package) = asking.json::<PackageJson>(&member_manifest)? {
                has_dependencies |= member_package.has_dependencies();
                push(member_manifest);
            }
        }
    }

    let install_root = if folder.is_empty() {
        asking.root.display().to_string()
    } else {
        let root = asking.root.display().to_string();
        let trimmed = root.trim_end_matches(['/', '\\']);
        if root.contains('\\') {
            format!("{trimmed}\\{}", folder.replace('/', "\\"))
        } else {
            format!("{trimmed}/{folder}")
        }
    };
    let values = BTreeMap::from([("install_root".to_owned(), install_root)]);
    let present = if has_dependencies {
        vec![relative_path::join(folder, "node_modules")]
    } else {
        Vec::new()
    };
    Ok(InputsAnswer {
        v: MessageVersion,
        files,
        values,
        present,
    })
}

/// Discovers every JS/TS workspace and standalone project under `asking.root`.
fn discover(asking: &Asking<'_>) -> Result<DiscoverAnswer, ExtensionError> {
    let tree = asking.walk_folders()?;
    let mut manifest_folders: Vec<String> = tree
        .folders
        .iter()
        .filter(|folder| {
            asking.is_file(&relative_path::join(folder, "package.json"))
                || asking.is_file(&relative_path::join(folder, "pnpm-workspace.yaml"))
        })
        .cloned()
        .collect();
    if manifest_folders.is_empty() {
        let mut read = vec!["package.json".to_owned(), "pnpm-workspace.yaml".to_owned()];
        read.extend(tree.ignore_files);
        return Ok(asking::empty_discover(read));
    }
    asking::depth_sorted(&mut manifest_folders);

    let mut read: Vec<String> = Vec::new();
    let mut read_seen: BTreeSet<String> = BTreeSet::new();
    let mut push_read = |path: String| {
        if read_seen.insert(path.clone()) {
            read.push(path);
        }
    };
    let mut ignore_recorded = false;
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    let mut excluded: BTreeSet<String> = BTreeSet::new();
    let mut found: Vec<FoundProject> = Vec::new();

    for folder in manifest_folders {
        if claimed.contains(&folder) || excluded.contains(&folder) {
            continue;
        }
        let pnpm_path = relative_path::join(&folder, "pnpm-workspace.yaml");
        let package_path = relative_path::join(&folder, "package.json");
        let pnpm_globs = read_pnpm_workspace(asking, &pnpm_path)?;
        if pnpm_globs.is_some() {
            push_read(pnpm_path.clone());
        }
        let package = asking.json::<PackageJson>(&package_path)?;
        if package.is_some() {
            push_read(package_path.clone());
        }

        let workspace_globs: Option<(Vec<String>, String)> = if let Some(globs) = pnpm_globs {
            Some((globs, pnpm_path))
        } else {
            package
                .as_ref()
                .and_then(|manifest| manifest.workspaces.as_ref())
                .map(|workspaces| {
                    (
                        workspaces.globs().to_vec(),
                        format!("workspaces in {package_path}"),
                    )
                })
        };

        if let Some((globs, source)) = workspace_globs {
            if !ignore_recorded {
                for ignore_file in &tree.ignore_files {
                    push_read(ignore_file.clone());
                }
                ignore_recorded = true;
            }
            record_ancestor_lockfiles(&folder, &mut push_read);
            let expanded = asking.expand_members_in(&folder, &tree.folders, &globs, &source)?;
            for removed in expanded.excluded {
                excluded.insert(removed);
            }

            let mut members = Vec::new();
            let mut any_member_dependencies = false;
            for member_folder in expanded.included {
                if !claimed.insert(member_folder.clone()) {
                    continue;
                }
                let member_manifest = relative_path::join(&member_folder, "package.json");
                let Some(member_package) = asking.json::<PackageJson>(&member_manifest)? else {
                    continue;
                };
                push_read(member_manifest);
                record_ancestor_lockfiles(&member_folder, &mut push_read);
                any_member_dependencies |= member_package.has_dependencies();
                members.push((member_folder, member_package));
            }

            let root_has_dependencies = package.as_ref().is_some_and(PackageJson::has_dependencies);
            let root_has_scripts = package
                .as_ref()
                .is_some_and(|manifest| !manifest.scripts.is_empty());
            let workspace_has_install =
                root_has_dependencies || any_member_dependencies || any_lockfile(asking, &folder);
            let root_is_project =
                root_has_scripts || (!members.is_empty() && workspace_has_install);

            if root_is_project {
                claimed.insert(folder.clone());
                found.push(FoundProject {
                    folder: folder.clone(),
                    workspace: Some(folder.clone()),
                    waits_for_install: None,
                    package,
                });
            }
            let waits = (root_is_project && workspace_has_install).then(|| folder.clone());
            for (member_folder, member_package) in members {
                found.push(FoundProject {
                    folder: member_folder,
                    workspace: Some(folder.clone()),
                    waits_for_install: waits.clone(),
                    package: Some(member_package),
                });
            }
        } else if let Some(package) = package
            && package.is_standalone_project()
        {
            record_ancestor_lockfiles(&folder, &mut push_read);
            claimed.insert(folder.clone());
            found.push(FoundProject {
                folder,
                workspace: None,
                waits_for_install: None,
                package: Some(package),
            });
        }
    }
    if !ignore_recorded {
        for ignore_file in &tree.ignore_files {
            push_read(ignore_file.clone());
        }
    }

    found.sort_by(|left, right| left.folder.cmp(&right.folder));
    let projects = resolve_edges(&found);
    Ok(DiscoverAnswer {
        v: MessageVersion,
        read,
        projects,
    })
}

/// Records every known lockfile path along `folder`'s ancestor chain so the
/// discovery cache invalidates if a lockfile is added, removed, or swapped.
fn record_ancestor_lockfiles(folder: &str, push_read: &mut impl FnMut(String)) {
    for ancestor in asking::ancestors(folder) {
        for lock in LOCKFILES {
            push_read(relative_path::join(&ancestor, lock));
        }
    }
}

/// Resolves intra-workspace and relative-path dependency edges across all
/// discovered JavaScript projects.
fn resolve_edges(found: &[FoundProject]) -> Vec<DiscoveredProject> {
    let by_workspace: BTreeMap<(&str, &str), &str> = found
        .iter()
        .filter_map(|project| {
            let workspace = project.workspace.as_deref()?;
            // Do not map the workspace root itself as a sibling target when it
            // only hosts root scripts/install.
            if project.folder == workspace {
                return None;
            }
            let name = project.package.as_ref()?.name.as_deref()?;
            Some(((workspace, name), project.folder.as_str()))
        })
        .collect();
    let all_folders: BTreeSet<&str> = found
        .iter()
        .map(|project| project.folder.as_str())
        .collect();
    let install_task: TaskName = "install".parse().expect("`install` is a valid task name");

    found
        .iter()
        .map(|project| {
            let mut depends: BTreeSet<String> = BTreeSet::new();
            if let Some(package) = &project.package {
                for (dependency, spec) in package.all_dependencies() {
                    if let Some(relative) = spec.as_str().and_then(relative_dependency_path)
                        && let Some(target) = asking::resolve_relative(&project.folder, relative)
                        && target != project.folder
                        && all_folders.contains(target.as_str())
                    {
                        depends.insert(relative_path::shown(&target).to_owned());
                        continue;
                    }
                    if let Some(workspace) = project.workspace.as_deref()
                        && let Some(target) = by_workspace.get(&(workspace, dependency.as_str()))
                        && *target != project.folder
                    {
                        depends.insert(relative_path::shown(target).to_owned());
                    }
                }
            }
            let after = project
                .waits_for_install
                .as_deref()
                .map(|workspace| {
                    vec![ProjectTask {
                        project: relative_path::shown(workspace).to_owned(),
                        task: install_task.clone(),
                    }]
                })
                .unwrap_or_default();
            DiscoveredProject {
                path: relative_path::shown(&project.folder).to_owned(),
                depends: depends.into_iter().collect(),
                after,
            }
        })
        .collect()
}

/// Extracts a workspace-relative path from a dependency specifier such as
/// `file:../../packages/ui`, `link:../lib`, `portal:../lib`, or
/// `workspace:../lib`.
fn relative_dependency_path(spec: &str) -> Option<&str> {
    let spec = spec.trim();
    for prefix in ["file:", "link:", "portal:"] {
        if let Some(rest) = spec.strip_prefix(prefix) {
            return (!rest.is_empty()).then_some(rest);
        }
    }
    if let Some(rest) = spec.strip_prefix("workspace:")
        && (rest.starts_with('.') || rest.contains('/'))
    {
        return Some(rest);
    }
    None
}

/// Determines whether `folder` is a JS workspace root, a member of an
/// enclosing JS workspace, or standalone.
fn project_role(asking: &Asking<'_>, folder: &str) -> Result<ProjectRole, ExtensionError> {
    let normalized = asking::normalize_folder(folder);
    if let Some(globs) = workspace_globs_at(asking, normalized)? {
        let tree = asking.walk_folders()?;
        let expanded = asking.expand_members_in(normalized, &tree.folders, &globs, "workspaces")?;
        let members = expanded
            .included
            .into_iter()
            .filter(|member| asking.is_file(&relative_path::join(member, "package.json")))
            .collect();
        return Ok(ProjectRole::WorkspaceRoot { members });
    }
    for ancestor in asking::ancestors(normalized) {
        if ancestor == normalized {
            continue;
        }
        let Some(globs) = workspace_globs_at(asking, &ancestor)? else {
            continue;
        };
        let tree = asking.walk_folders()?;
        let expanded = asking.expand_members_in(&ancestor, &tree.folders, &globs, "workspaces")?;
        if expanded.included.iter().any(|member| member == normalized) {
            return Ok(ProjectRole::WorkspaceMember);
        }
    }
    Ok(ProjectRole::Standalone)
}

/// Returns the workspace member globs declared at `folder` via
/// `pnpm-workspace.yaml` or `package.json` `workspaces`, if any.
fn workspace_globs_at(
    asking: &Asking<'_>,
    folder: &str,
) -> Result<Option<Vec<String>>, ExtensionError> {
    let pnpm_path = relative_path::join(folder, "pnpm-workspace.yaml");
    if let Some(globs) = read_pnpm_workspace(asking, &pnpm_path)? {
        return Ok(Some(globs));
    }
    let package_path = relative_path::join(folder, "package.json");
    if let Some(package) = asking.json::<PackageJson>(&package_path)?
        && let Some(workspaces) = package.workspaces
    {
        return Ok(Some(workspaces.globs().to_vec()));
    }
    Ok(None)
}

/// Detects the package manager for `folder` by walking upward from `folder`
/// to the workspace root, checking `packageManager` fields first and then
/// lockfiles / `pnpm-workspace.yaml`.
fn detect_package_manager(
    asking: &Asking<'_>,
    folder: &str,
) -> Result<PackageManager, ExtensionError> {
    let chain = asking::ancestors(folder);
    for ancestor in chain.iter().rev() {
        let manifest = relative_path::join(ancestor, "package.json");
        if let Some(package) = asking.json::<PackageJson>(&manifest)?
            && let Some(field) = package.package_manager.as_deref()
            && let Some(manager) = PackageManager::parse_field(field)
        {
            return Ok(manager);
        }
    }
    for ancestor in chain.iter().rev() {
        if asking.is_file(&relative_path::join(ancestor, "pnpm-workspace.yaml"))
            || asking.is_file(&relative_path::join(ancestor, "pnpm-lock.yaml"))
        {
            return Ok(PackageManager::Pnpm);
        }
        if asking.is_file(&relative_path::join(ancestor, "bun.lock"))
            || asking.is_file(&relative_path::join(ancestor, "bun.lockb"))
        {
            return Ok(PackageManager::Bun);
        }
        if asking.is_file(&relative_path::join(ancestor, "yarn.lock")) {
            return Ok(PackageManager::Yarn);
        }
        if asking.is_file(&relative_path::join(ancestor, "package-lock.json")) {
            return Ok(PackageManager::Npm);
        }
    }
    Ok(PackageManager::Npm)
}

/// Whether any known JS lockfile exists directly in `folder`.
fn any_lockfile(asking: &Asking<'_>, folder: &str) -> bool {
    LOCKFILES
        .iter()
        .any(|lock| asking.is_file(&relative_path::join(folder, lock)))
}

/// Whether any matched workspace member declares dependencies in its
/// `package.json`.
fn any_member_has_dependencies(
    asking: &Asking<'_>,
    members: &[String],
) -> Result<bool, ExtensionError> {
    for member in members {
        let manifest = relative_path::join(member, "package.json");
        if let Some(package) = asking.json::<PackageJson>(&manifest)?
            && package.has_dependencies()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Builds the tasks for one JS project: an optional local `install` task plus
/// one task per `package.json` script.
fn build_tasks(
    package: Option<&PackageJson>,
    manager: PackageManager,
    owns_install: bool,
    has_lockfile: bool,
) -> Result<BTreeMap<TaskName, TaskTable>, String> {
    let mut tasks = BTreeMap::new();
    let install_name: TaskName = "install".parse().expect("`install` is a valid task name");
    if owns_install {
        tasks.insert(
            install_name.clone(),
            TaskTable {
                run: vec![manager.install_command(has_lockfile).to_owned()],
                description: Some(format!("Install dependencies with {}", manager.as_str())),
                inputs: Some(Vec::new()),
                outputs: Some(Vec::new()),
                cache: Some(true),
                local: Some(true),
                ..TaskTable::default()
            },
        );
    }

    let Some(package) = package else {
        return Ok(tasks);
    };
    let inferred_outputs = infer_build_outputs(package);
    let mut sources: BTreeMap<TaskName, &str> = BTreeMap::new();
    for (script, command) in &package.scripts {
        if owns_install && script == "install" {
            // `scripts.install` is a lifecycle hook executed automatically by
            // `<pm> install`, so avoid colliding with the install task.
            continue;
        }
        let name: TaskName = script
            .replace(':', "-")
            .parse()
            .map_err(|error| format!("the script `{script}` gives no task name: {error}"))?;
        if let Some(first) = sources.insert(name.clone(), script) {
            return Err(format!(
                "the scripts `{first}` and `{script}` both give the task `{name}`; rename one of them"
            ));
        }
        let description = if script.contains(':') {
            format!("{} script `{script}`: {command}", manager.as_str())
        } else {
            format!("{} script: {command}", manager.as_str())
        };

        let kind = classify_script(name.as_str());
        let mut after = Vec::new();
        if owns_install {
            after.push(TaskReference::Local(install_name.clone()));
        }
        if waits_for_upstream_build(kind, name.as_str()) {
            after.push(TaskReference::Dependencies(
                "build".parse().expect("`build` is a valid task name"),
            ));
        }

        let (outputs, cache, local, confirm) = match kind {
            // package.json's artifact fields describe the package's own build, so a
            // `build-*` script, which builds something else (a Storybook, say), infers none.
            ScriptKind::Build
                if inferred_outputs.is_empty() || name.as_str().starts_with("build-") =>
            {
                (Vec::new(), Some(false), None, None)
            }
            ScriptKind::Build => (inferred_outputs.clone(), Some(true), None, None),
            ScriptKind::Check => (Vec::new(), Some(true), None, None),
            ScriptKind::Deploy => (
                Vec::new(),
                Some(false),
                Some(true),
                Some(format!("Runs {} script `{script}`", manager.as_str())),
            ),
            ScriptKind::Local => (Vec::new(), Some(false), Some(true), None),
        };

        tasks.insert(
            name,
            TaskTable {
                run: vec![manager.run_script(script)],
                description: Some(description),
                after: (!after.is_empty()).then_some(after),
                inputs: Some(Pattern::defaults()),
                outputs: Some(outputs),
                cache,
                local,
                confirm,
                ..TaskTable::default()
            },
        );
    }
    Ok(tasks)
}

/// How an inferred `package.json` script participates in caching and CI.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptKind {
    /// Compiled artifact builder (`build`, `build-*`, `compile`, `bundle`).
    Build,
    /// Read-only verification step (`test`, `lint`, `check`, `typecheck`,
    /// `types`, `verify`, `format-check`, `fmt-check`).
    Check,
    /// Deployment or package publish script (`deploy`, `publish`, `release`).
    Deploy,
    /// Dev server, watcher, cache cleaner, mutating formatter, lifecycle hook,
    /// or ad-hoc helper script: runnable locally via `urepo run`, never cached
    /// or scheduled in CI.
    Local,
}

/// Classifies a normalized JS task name into its caching and CI role. A
/// script that watches or clears caches is local whatever its prefix, so
/// `test-watch` never runs in CI.
fn classify_script(task: &str) -> ScriptKind {
    if task == "watch"
        || task.ends_with("-watch")
        || task.ends_with("-cache-clear")
        || task.ends_with("-clean")
    {
        return ScriptKind::Local;
    }
    if task == "build" || task.starts_with("build-") || matches!(task, "compile" | "bundle") {
        return ScriptKind::Build;
    }
    if task == "test"
        || task.starts_with("test-")
        || task == "lint"
        || task.starts_with("lint-")
        || task == "check"
        || task.starts_with("check-")
        || task == "typecheck"
        || task.starts_with("typecheck-")
        || matches!(task, "types" | "verify" | "format-check" | "fmt-check")
    {
        return ScriptKind::Check;
    }
    if task == "deploy"
        || task.starts_with("deploy-")
        || task == "publish"
        || task.starts_with("publish-")
        || task == "release"
        || task.starts_with("release-")
    {
        return ScriptKind::Deploy;
    }
    ScriptKind::Local
}

/// Whether `task` depends on upstream shared packages having built first.
fn waits_for_upstream_build(kind: ScriptKind, task: &str) -> bool {
    matches!(
        kind,
        ScriptKind::Build | ScriptKind::Check | ScriptKind::Deploy
    ) || task == "dev"
        || task.starts_with("dev-")
        || task == "start"
        || task.starts_with("start-")
        || task == "serve"
        || task.starts_with("serve-")
        || task == "preview"
        || task.starts_with("preview-")
}

/// Which `package.json` field supplied a candidate output path.
#[derive(Clone, Copy)]
enum OutputSource {
    /// Entry-point file paths (`main`, `module`, `types`, `typings`, `exports`,
    /// `bin`): a bare name without a slash is a root file, not a directory.
    FileField,
    /// Entries in `files`: a bare name such as `"dist"` names a directory.
    FilesList,
}

/// Infers top-level output directories from `package.json` artifact metadata
/// (`main`, `module`, `types`, `typings`, `exports`, `files`, `bin`).
fn infer_build_outputs(package: &PackageJson) -> Vec<String> {
    let mut raw = Vec::new();
    let entry_points = [
        package.main.as_deref(),
        package.module.as_deref(),
        package.types.as_deref(),
        package.typings.as_deref(),
    ];
    raw.extend(entry_points.into_iter().flatten());
    if let Some(exports) = &package.exports {
        collect_json_strings(exports, &mut raw);
    }
    if let Some(bin) = &package.bin {
        collect_json_strings(bin, &mut raw);
    }
    let mut dirs = BTreeSet::new();
    for path in raw {
        if let Some(dir) = output_dir_of(path, OutputSource::FileField) {
            dirs.insert(dir);
        }
    }
    if let Some(files) = &package.files {
        for entry in files {
            if let Some(dir) = output_dir_of(entry, OutputSource::FilesList) {
                dirs.insert(dir);
            }
        }
    }
    dirs.into_iter().collect()
}

/// Collects every string leaf from a JSON value (`exports` or `bin`).
fn collect_json_strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text.as_str()),
        Value::Array(items) => {
            for item in items {
                collect_json_strings(item, out);
            }
        }
        Value::Object(map) => {
            for entry in map.values() {
                collect_json_strings(entry, out);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Extracts the top-level generated output directory from a `package.json`
/// artifact path, skipping source folders and root-level files.
fn output_dir_of(raw: &str, source: OutputSource) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('!')
        || trimmed.starts_with('/')
        || trimmed.starts_with("..")
        || trimmed.starts_with('*')
    {
        return None;
    }
    let trimmed = trimmed.strip_prefix("./").unwrap_or(trimmed);
    let trimmed = trimmed.trim_end_matches('/');
    let (first, has_slash) = match trimmed.split_once('/') {
        Some((head, _)) => (head, true),
        None => (trimmed, false),
    };
    // A `files` entry that names one file inside a folder, such as
    // `server/proxy.mjs`, ships that file as it is: its folder holds sources.
    if matches!(source, OutputSource::FilesList) && has_slash {
        let last = trimmed.rsplit('/').next().unwrap_or(trimmed);
        if last.contains('.') && !last.contains(['*', '?', '[', ']', '{', '}']) {
            return None;
        }
    }
    if first.is_empty()
        || first == "."
        || first == ".."
        || first.contains(['*', '?', '[', ']', '{', '}'])
    {
        return None;
    }
    if !has_slash {
        if matches!(source, OutputSource::FileField) {
            return None;
        }
        // Skip bare root files like `README.md`, `index.js`, or `LICENSE`.
        let is_dot_output = DOT_OUTPUT_DIRS.contains(&first);
        if (!is_dot_output && first.contains('.'))
            || first
                .chars()
                .all(|character| character.is_ascii_uppercase() || character == '_')
        {
            return None;
        }
    }
    if NON_OUTPUT_DIRS.contains(&first) {
        return None;
    }
    if first.starts_with('.') && !DOT_OUTPUT_DIRS.contains(&first) {
        return None;
    }
    Some(first.to_owned())
}

/// Reads the `packages` globs from `pnpm-workspace.yaml` when the file exists.
fn read_pnpm_workspace(
    asking: &Asking<'_>,
    relative: &str,
) -> Result<Option<Vec<String>>, ExtensionError> {
    let Some(text) = asking.text(relative)? else {
        return Ok(None);
    };
    let packages = parse_pnpm_workspace(&text)
        .map_err(|reason| asking.failed(format!("{relative}: {reason}")))?;
    Ok((!packages.is_empty()).then_some(packages))
}

/// Parses the `packages` list from a `pnpm-workspace.yaml` document (block
/// sequence or single-line flow sequence).
fn parse_pnpm_workspace(text: &str) -> Result<Vec<String>, String> {
    let mut packages = Vec::new();
    let mut in_packages = false;
    let mut base_indent = 0usize;

    for raw_line in text.lines() {
        let stripped = strip_yaml_comment(raw_line);
        let trimmed = stripped.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        let indent = raw_line.len() - raw_line.trim_start_matches(' ').len();
        if in_packages {
            if let Some(rest) = trimmed.strip_prefix('-') {
                let is_item = rest.is_empty() || rest.starts_with([' ', '\t']);
                if is_item && indent >= base_indent {
                    let item = unquote_yaml(rest.trim())?;
                    if !item.is_empty() {
                        packages.push(item);
                    }
                    continue;
                }
            }
            if indent <= base_indent {
                in_packages = false;
            } else {
                continue;
            }
        }

        if indent == 0
            && let Some(after_key) = trimmed.strip_prefix("packages:")
        {
            let value = after_key.trim();
            if value.is_empty() {
                in_packages = true;
                base_indent = indent;
            } else if let Some(inner) = value
                .strip_prefix('[')
                .and_then(|slice| slice.strip_suffix(']'))
            {
                for entry in split_yaml_flow(inner) {
                    let item = unquote_yaml(entry.trim())?;
                    if !item.is_empty() {
                        packages.push(item);
                    }
                }
            } else {
                return Err(format!("expected a list under `packages`, found `{value}`"));
            }
        }
    }
    Ok(packages)
}

/// Strips a `#` YAML comment outside single or double quotes.
fn strip_yaml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev_space = true;
    for (index, character) in line.char_indices() {
        match (quote, character) {
            (None, '\'' | '"') => quote = Some(character),
            (Some(open), current) if open == current => quote = None,
            (None, '#') if prev_space => return &line[..index],
            _ => {}
        }
        prev_space = character.is_whitespace();
    }
    line
}

/// Splits a YAML flow list body on commas outside quotes.
fn split_yaml_flow(inner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut quote: Option<char> = None;
    for (index, character) in inner.char_indices() {
        match (quote, character) {
            (None, '\'' | '"') => quote = Some(character),
            (Some(open), current) if open == current => quote = None,
            (None, ',') => {
                parts.push(&inner[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts
}

/// Unquotes a single-quoted, double-quoted, or bare YAML scalar.
fn unquote_yaml(text: &str) -> Result<String, String> {
    if text.is_empty() {
        return Ok(String::new());
    }
    if let Some(rest) = text.strip_prefix('\'') {
        let Some(inner) = rest.strip_suffix('\'') else {
            return Err(format!("unterminated single quote in `{text}`"));
        };
        return Ok(inner.replace("''", "'"));
    }
    if let Some(rest) = text.strip_prefix('"') {
        let Some(inner) = rest.strip_suffix('"') else {
            return Err(format!("unterminated double quote in `{text}`"));
        };
        return Ok(inner.to_owned());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pnpm_workspace_parses_block_and_flow_lists() {
        let block = "\
# workspace packages
packages:
  - \"apps/*\"
  - 'packages/*' # shared libs
  - !packages/legacy
catalog:
  react: ^19.0.0
";
        assert_eq!(
            parse_pnpm_workspace(block).unwrap(),
            ["apps/*", "packages/*", "!packages/legacy"]
        );

        let flow = "packages: ['apps/*', \"packages/*\", !packages/old]\n";
        assert_eq!(
            parse_pnpm_workspace(flow).unwrap(),
            ["apps/*", "packages/*", "!packages/old"]
        );
    }

    #[test]
    fn build_outputs_are_inferred_without_capturing_source_folders() {
        let pkg: PackageJson = serde_json::from_str(
            r#"{
              "name": "@acme/ui",
              "main": "./dist/cjs/index.js",
              "module": "./dist/esm/index.mjs",
              "types": "types/index.d.ts",
              "exports": {
                ".": { "import": "./dist/esm/index.mjs", "default": "./src/index.ts" }
              },
              "files": ["dist", "lib/**", "README.md", "LICENSE", "src"]
            }"#,
        )
        .unwrap();
        assert_eq!(infer_build_outputs(&pkg), ["dist", "lib", "types"]);
    }

    #[test]
    fn a_files_entry_naming_one_file_in_a_folder_is_no_output() {
        let pkg: PackageJson = serde_json::from_str(
            r#"{
              "name": "@acme/ui",
              "exports": { ".": "./dist/index.js" },
              "files": ["dist", "server/proxy.mjs", "lib/**/*.js", "bin/cli.js"],
              "bin": "./bin/cli.js"
            }"#,
        )
        .unwrap();
        assert_eq!(infer_build_outputs(&pkg), ["bin", "dist", "lib"]);
    }
}
