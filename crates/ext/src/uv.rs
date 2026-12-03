//! The built-in `uv` extension: workspaces, standalone Python projects,
//! workspace and path dependencies, and check tasks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::IgnoredAny;
use urepo_core::config::TaskTable;
use urepo_core::extension::{
    DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ExtensionError, InputsAnswer,
    InputsRequest, MessageVersion, Question, Reply, TasksAnswer, TasksRequest,
};
use urepo_core::model::{ExtensionName, TaskName, relative_path};
use urepo_sys::Sys;

use crate::asking::{self, Asking, FileScope};

/// Manifest file names watched for discovery cache invalidation.
const DETECT_FILES: [&str; 1] = ["pyproject.toml"];

/// Enclosing lockfiles and workspace manifests hashed into every task key.
const SHARED_FILES: [(&str, FileScope); 2] = [
    ("uv.lock", FileScope::Ancestors),
    ("pyproject.toml", FileScope::StrictAncestors),
];

/// Detects uv workspaces and standalone Python projects anywhere in the
/// repository, and supplies `test`, `lint`, and `types` to the projects that
/// configure them.
///
/// Every folder with `[tool.uv.workspace]` expands its member globs relative
/// to that folder; any `[project]` table at the workspace root, inside a
/// workspace, or standalone outside a workspace becomes a project. Edges are
/// inferred from `[tool.uv.sources]` entries specifying `workspace = true`
/// (within the same uv workspace) or a relative `path` pointing to another
/// discovered project anywhere in the repository. Only `dependencies` and
/// `optional-dependencies` count: dependency groups are for development and
/// may depend on each other in both directions.
pub struct Uv {
    name: ExtensionName,
    root: PathBuf,
}

impl Uv {
    /// The extension for the workspace at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            name: asking::name("uv"),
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

/// The parts of a `pyproject.toml` that urepo reads.
#[derive(Default, Deserialize)]
struct Pyproject {
    project: Option<PythonProject>,
    #[serde(default)]
    tool: Tool,
}

/// `[project]`. Python calls what it describes a package.
#[derive(Deserialize)]
struct PythonProject {
    name: String,
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default, rename = "optional-dependencies")]
    optional_dependencies: BTreeMap<String, Vec<String>>,
}

/// `[tool]`: a table is configured when it is there, whatever it holds.
#[derive(Default, Deserialize)]
struct Tool {
    #[serde(default)]
    uv: UvTable,
    pytest: Option<PytestTable>,
    ruff: Option<IgnoredAny>,
    mypy: Option<IgnoredAny>,
    pyright: Option<IgnoredAny>,
    ty: Option<IgnoredAny>,
}

/// The `[tool.uv]` table of a `pyproject.toml`.
#[derive(Default, Deserialize)]
struct UvTable {
    package: Option<bool>,
    workspace: Option<WorkspaceTable>,
    #[serde(default)]
    sources: BTreeMap<String, UvSource>,
}

/// One entry in `[tool.uv.sources]`, which may be a single table or a list of alternatives.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum UvSource {
    Entry {
        #[serde(default)]
        workspace: Option<bool>,
        #[serde(default)]
        path: Option<String>,
    },
    Alternatives(Vec<Self>),
    Other(IgnoredAny),
}

impl UvSource {
    /// Whether this `[tool.uv.sources]` entry, or one of its alternatives, is
    /// `workspace = true`.
    fn is_workspace(&self) -> bool {
        match self {
            Self::Entry { workspace, .. } => *workspace == Some(true),
            Self::Alternatives(alternatives) => alternatives.iter().any(Self::is_workspace),
            Self::Other(_) => false,
        }
    }

    /// Collects every local `path` target named in this source entry.
    fn collect_paths<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Entry {
                path: Some(path), ..
            } => out.push(path.as_str()),
            Self::Entry { path: None, .. } | Self::Other(_) => {}
            Self::Alternatives(alternatives) => {
                for alternative in alternatives {
                    alternative.collect_paths(out);
                }
            }
        }
    }
}

/// The `[tool.uv.workspace]` member and exclusion globs.
#[derive(Deserialize)]
struct WorkspaceTable {
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
}

/// The `[tool.pytest]` table, checked for `ini_options` to infer a `test` task.
#[derive(Deserialize)]
struct PytestTable {
    ini_options: Option<IgnoredAny>,
}

/// A discovered Python project and the uv workspace it belongs to, if any.
struct Member {
    /// Normalized workspace-relative folder (`""` for the root).
    folder: String,
    /// Enclosing uv workspace root folder (`""` for root), or `None` when
    /// standalone.
    workspace: Option<String>,
    name: String,
    pyproject: Pyproject,
}

impl Extension for Uv {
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
            let manifest = relative_path::join(&request.project, "pyproject.toml");
            let Some(pyproject) = asking.toml::<Pyproject>(&manifest)? else {
                return Ok(None);
            };
            let tests = asking.is_folder(&relative_path::join(&request.project, "tests"));
            Ok(Some(TasksAnswer {
                v: MessageVersion,
                tasks: tasks(&pyproject.tool, tests),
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
            let files = asking.ancestor_files(&request.project, &SHARED_FILES);
            Ok(Some(InputsAnswer {
                v: MessageVersion,
                files,
                values: BTreeMap::new(),
                present: Vec::new(),
            }))
        })
    }
}

/// The projects and edges of every uv workspace and standalone Python project
/// under `asking.root`.
fn discover(asking: &Asking<'_>) -> Result<DiscoverAnswer, ExtensionError> {
    let tree = asking.walk_folders()?;
    let mut manifest_folders: Vec<String> = tree
        .folders
        .iter()
        .filter(|folder| asking.is_file(&relative_path::join(folder, "pyproject.toml")))
        .cloned()
        .collect();
    if manifest_folders.is_empty() {
        let mut read = vec!["pyproject.toml".to_owned()];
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
    let mut found: Vec<Member> = Vec::new();
    let mut workspace_sources: BTreeMap<String, BTreeMap<String, UvSource>> = BTreeMap::new();

    for folder in manifest_folders {
        if claimed.contains(&folder) || excluded.contains(&folder) {
            continue;
        }
        let manifest = relative_path::join(&folder, "pyproject.toml");
        let Some(pyproject) = asking.toml::<Pyproject>(&manifest)? else {
            continue;
        };
        push_read(manifest.clone());

        if let Some(workspace) = &pyproject.tool.uv.workspace {
            if !ignore_recorded {
                for ignore_file in &tree.ignore_files {
                    push_read(ignore_file.clone());
                }
                ignore_recorded = true;
            }
            let patterns: Vec<String> = workspace
                .members
                .iter()
                .cloned()
                .chain(
                    workspace
                        .exclude
                        .iter()
                        .map(|pattern| format!("!{pattern}")),
                )
                .collect();
            let expanded = asking.expand_members_in(
                &folder,
                &tree.folders,
                &patterns,
                &format!("[tool.uv.workspace] in {manifest}"),
            )?;
            for removed in expanded.excluded {
                excluded.insert(removed);
            }
            workspace_sources.insert(folder.clone(), pyproject.tool.uv.sources.clone());
            if let Some(project) = &pyproject.project
                && !is_virtual_workspace_root(asking, &folder, &pyproject)
            {
                claimed.insert(folder.clone());
                found.push(Member {
                    folder: folder.clone(),
                    workspace: Some(folder.clone()),
                    name: project.name.clone(),
                    pyproject,
                });
            }
            for member_folder in expanded.included {
                if !claimed.insert(member_folder.clone()) {
                    continue;
                }
                let member_manifest = relative_path::join(&member_folder, "pyproject.toml");
                let Some(member_pyproject) = asking.toml::<Pyproject>(&member_manifest)? else {
                    continue;
                };
                push_read(member_manifest);
                if let Some(project) = &member_pyproject.project {
                    found.push(Member {
                        folder: member_folder,
                        workspace: Some(folder.clone()),
                        name: project.name.clone(),
                        pyproject: member_pyproject,
                    });
                }
            }
        } else if let Some(project) = &pyproject.project {
            claimed.insert(folder.clone());
            found.push(Member {
                folder,
                workspace: None,
                name: project.name.clone(),
                pyproject,
            });
        }
    }
    if !ignore_recorded {
        for ignore_file in &tree.ignore_files {
            push_read(ignore_file.clone());
        }
    }

    found.sort_by(|left, right| left.folder.cmp(&right.folder));
    Ok(DiscoverAnswer {
        v: MessageVersion,
        read,
        projects: edges(&found, &workspace_sources),
    })
}

/// Each discovered project, with the projects it depends on through
/// `workspace = true` (within its uv workspace) or relative `path` sources
/// (anywhere in the repository).
fn edges(
    found: &[Member],
    workspace_sources: &BTreeMap<String, BTreeMap<String, UvSource>>,
) -> Vec<DiscoveredProject> {
    let by_workspace: BTreeMap<(&str, String), &str> = found
        .iter()
        .filter_map(|member| {
            let ws = member.workspace.as_deref()?;
            Some(((ws, normalized(&member.name)), member.folder.as_str()))
        })
        .collect();
    let all_folders: BTreeSet<&str> = found.iter().map(|member| member.folder.as_str()).collect();

    found
        .iter()
        .map(|member| {
            // Effective `[tool.uv.sources]`: enclosing workspace sources overlaid
            // by the project's own sources, preserving which folder declared each
            // entry so relative `path` sources resolve from the declaring file.
            let mut sources: BTreeMap<String, (&str, &UvSource)> = BTreeMap::new();
            if let Some(ws) = &member.workspace
                && let Some(root_sources) = workspace_sources.get(ws)
            {
                for (name, source) in root_sources {
                    sources.insert(normalized(name), (ws.as_str(), source));
                }
            }
            for (name, source) in &member.pyproject.tool.uv.sources {
                sources.insert(normalized(name), (member.folder.as_str(), source));
            }

            let project = member.pyproject.project.as_ref();
            let requirements = project.into_iter().flat_map(|project| {
                project
                    .dependencies
                    .iter()
                    .chain(project.optional_dependencies.values().flatten())
            });
            let mut depends: BTreeSet<String> = BTreeSet::new();
            for requirement in requirements {
                let name = normalized(requirement_name(requirement));
                let Some((declared_in, source)) = sources.get(&name) else {
                    continue;
                };
                if source.is_workspace()
                    && let Some(ws) = member.workspace.as_deref()
                    && let Some(target) = by_workspace.get(&(ws, name.clone()))
                    && *target != member.folder
                {
                    depends.insert(relative_path::shown(target).to_owned());
                }
                let mut paths = Vec::new();
                source.collect_paths(&mut paths);
                for path in paths {
                    if let Some(target) = asking::resolve_relative(declared_in, path)
                        && target != member.folder
                        && all_folders.contains(target.as_str())
                    {
                        depends.insert(relative_path::shown(&target).to_owned());
                    }
                }
            }
            DiscoveredProject {
                path: relative_path::shown(&member.folder).to_owned(),
                depends: depends.into_iter().collect(),
                after: Vec::new(),
            }
        })
        .collect()
}

/// The name a requirement such as `core[extra]>=1; python_version>'3.9'`
/// asks for.
fn requirement_name(requirement: &str) -> &str {
    let requirement = requirement.trim();
    let end = requirement
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
        })
        .unwrap_or(requirement.len());
    &requirement[..end]
}

/// A name as Python compares it: lower case, with every run of `-`, `_` and
/// `.` as one `-`.
fn normalized(name: &str) -> String {
    let mut normalized = String::with_capacity(name.len());
    let mut separated = false;
    for character in name.chars() {
        if matches!(character, '-' | '_' | '.') {
            separated = true;
        } else {
            if separated {
                normalized.push('-');
                separated = false;
            }
            normalized.push(character.to_ascii_lowercase());
        }
    }
    normalized
}

/// The tasks that a project configures.
fn tasks(tool: &Tool, has_tests_folder: bool) -> BTreeMap<TaskName, TaskTable> {
    let mut tasks = BTreeMap::new();
    let mut add = |name: &str, run: &str, description: &str| {
        tasks.insert(
            name.parse().expect("a built-in task name is valid"),
            asking::default_task(run.to_owned(), description),
        );
    };
    let pytest = tool
        .pytest
        .as_ref()
        .is_some_and(|pytest| pytest.ini_options.is_some());
    if pytest || has_tests_folder {
        add(
            "test",
            "uv run --locked pytest",
            "Run the project's tests with pytest",
        );
    }
    if tool.ruff.is_some() {
        add(
            "lint",
            "uv run --locked ruff check .",
            "Check the project with Ruff",
        );
        add(
            "format",
            "uv run --locked ruff format --check .",
            "Check the project's formatting with Ruff",
        );
    }
    if tool.mypy.is_some() {
        add("types", "uv run --locked mypy .", "Check types with mypy");
    } else if tool.pyright.is_some() {
        add(
            "types",
            "uv run --locked pyright",
            "Check types with Pyright",
        );
    } else if tool.ty.is_some() {
        add("types", "uv run --locked ty check", "Check types with ty");
    }
    tasks
}

/// Whether `pyproject` at `folder` is only a virtual uv workspace container
/// (`[tool.uv] package = false`) with no dependencies and no inferred tasks.
fn is_virtual_workspace_root(asking: &Asking<'_>, folder: &str, pyproject: &Pyproject) -> bool {
    pyproject.tool.uv.package == Some(false)
        && pyproject.project.as_ref().is_some_and(|project| {
            project.dependencies.is_empty() && project.optional_dependencies.is_empty()
        })
        && tasks(
            &pyproject.tool,
            asking.is_folder(&relative_path::join(folder, "tests")),
        )
        .is_empty()
}
