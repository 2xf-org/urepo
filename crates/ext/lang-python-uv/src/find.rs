//! The question `find`: the uv projects of a repository, and their links.

use std::collections::BTreeMap;

use urepo_api::path as folder;
use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundLink, FoundProject, ManifestFailure, Workspace,
};
use urepo_sys::Sys;

use crate::lock::{LOCKFILE, Lock};
use crate::pyproject::{self, MANIFEST, Pyproject, PythonProject, Source, UvTable};

/// The root files of a workspace that a build needs, when they are there.
const ROOT_FILES: [&str; 4] = ["pyproject.toml", "uv.lock", ".python-version", UV_TOML];

/// The command that installs the dependencies of a workspace of one
/// project.
const INSTALL: &str = "uv sync --frozen";

/// The command that installs the dependencies of every member of a
/// workspace.
const INSTALL_ALL: &str = "uv sync --frozen --all-packages";

/// The folder that keeps the downloads of uv between CI runs.
const KEEP: &str = "~/.cache/uv";

/// A project, with the workspace that holds it.
struct Member {
    folder: String,
    workspace: String,
    project: PythonProject,
    /// `[dependency-groups]` and `[tool.uv] dev-dependencies`.
    groups: Vec<String>,
    /// `[tool.uv.sources]` of its workspace root, then its own, by normalized
    /// name, each with the folder of the file that writes it.
    sources: BTreeMap<String, (String, Source)>,
    /// Each folder or file that its manifest, and the `[tool.uv]` of its
    /// workspace root, name, with the folder of the file that writes it.
    paths: Vec<(String, String)>,
}

/// The name of the file of the settings of uv beside a workspace root.
const UV_TOML: &str = "uv.toml";

/// What the root of each workspace with members makes every member reach,
/// by the folder of the workspace.
type Roots = BTreeMap<String, Vec<String>>;

/// The folder of the workspace of each folder that a workspace holds.
type WorkspaceOf = BTreeMap<String, String>;

/// A folder whose manifest cannot be read, with its workspace.
struct Unreadable {
    folder: String,
    workspace: String,
    failure: ManifestFailure,
}

/// The paths of each file of the repository that `[tool.uv]` of the root of
/// each workspace with members names, as written, by the folder of the
/// workspace.
type RootPaths = BTreeMap<String, Vec<String>>;

/// Answers `find` for the folders of `question`. A manifest that cannot
/// be read gives a project with its failure, and no links.
pub(crate) fn find(sys: &dyn Sys, question: &FindQuestion) -> Result<FindAnswer, ExtensionError> {
    let mut manifests: Vec<(String, Pyproject)> = Vec::new();
    let mut failures: Vec<(String, ManifestFailure)> = Vec::new();
    let mut read = Vec::new();
    let mut folders = question.folders.clone();
    folders.sort_by_key(|folder| (depth(folder), folder.clone()));
    for folder in &folders {
        let pyproject = match pyproject::read(sys, &question.root, folder) {
            Ok(Some(pyproject)) => pyproject,
            Ok(None) => continue,
            Err(error) => {
                read.push(folder::join(folder, MANIFEST));
                failures.push((
                    folder.clone(),
                    ManifestFailure::from_message(&error.to_string()),
                ));
                continue;
            }
        };
        read.push(folder::join(folder, MANIFEST));
        manifests.push((folder.clone(), pyproject));
    }
    let (members, roots, workspace_of) = members(&question.folders, manifests)?;
    let unreadable: Vec<Unreadable> = failures
        .into_iter()
        .map(|(folder, failure)| Unreadable {
            workspace: workspace_of
                .get(&folder)
                .cloned()
                .unwrap_or_else(|| folder.clone()),
            folder,
            failure,
        })
        .collect();
    let mut workspaces: BTreeMap<String, Workspace> = BTreeMap::new();
    let placed: Vec<(&String, &String)> = members
        .iter()
        .map(|member| (&member.folder, &member.workspace))
        .chain(
            unreadable
                .iter()
                .map(|each| (&each.folder, &each.workspace)),
        )
        .collect();
    for (_, path) in &placed {
        let shared = placed
            .iter()
            .any(|(folder, workspace)| workspace == path && folder != path);
        workspaces
            .entry((*path).clone())
            .or_insert_with(|| workspace(sys, question, path, shared));
    }
    let mut locks: BTreeMap<String, Option<Lock>> = BTreeMap::new();
    for workspace in workspaces.values() {
        let lock = workspace.lockfile.as_ref().and_then(|lockfile| {
            let path = folder::join(&workspace.path, lockfile);
            let bytes = sys.read(&question.root.join(&path)).ok();
            read.push(path);
            Lock::parse(&String::from_utf8_lossy(&bytes?))
        });
        locks.insert(workspace.path.clone(), lock);
    }
    let mut settings: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for workspace in workspaces.values() {
        if !workspace.files.iter().any(|file| file == UV_TOML) {
            continue;
        }
        let path = folder::join(&workspace.path, UV_TOML);
        read.push(path.clone());
        let text = match sys.read(&question.root.join(&path)) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => {
                return Err(ExtensionError::new(format!(
                    "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
                )));
            }
        };
        let table: UvTable = toml_edit::de::from_str(&text).map_err(|error| {
            ExtensionError::new(format!(
                "{path} cannot be read: {error}\n  fix: correct {path}"
            ))
        })?;
        let named = table
            .paths()
            .into_iter()
            .filter_map(|named| folder::resolve(&workspace.path, named))
            .collect();
        settings.insert(&workspace.path, named);
    }
    read.sort();
    let projects = members
        .iter()
        .map(|member| {
            let root = roots.get(&member.workspace).map_or(&[][..], Vec::as_slice);
            let locked = locks
                .get(&member.workspace)
                .and_then(Option::as_ref)
                .and_then(|lock| lock.used(&member.project.name, root))
                .map(|used| used.fingerprint());
            let shared = settings
                .get(member.workspace.as_str())
                .map_or(&[][..], Vec::as_slice);
            FoundProject {
                path: member.folder.clone(),
                workspace: member.workspace.clone(),
                needs: links(member, &members, &unreadable, shared),
                locked,
                failure: None,
            }
        })
        .chain(unreadable.iter().map(|each| FoundProject {
            path: each.folder.clone(),
            workspace: each.workspace.clone(),
            needs: Vec::new(),
            locked: None,
            failure: Some(each.failure.clone()),
        }))
        .collect();
    Ok(FindAnswer {
        workspaces: workspaces.into_values().collect(),
        projects,
        read,
    })
}

/// The projects of `manifests`, each with its workspace, what the root of
/// each workspace with members makes every member reach, and the workspace
/// of each folder that a workspace holds.
fn members(
    folders: &[String],
    manifests: Vec<(String, Pyproject)>,
) -> Result<(Vec<Member>, Roots, WorkspaceOf), ExtensionError> {
    let mut workspace_of = WorkspaceOf::new();
    let mut root_paths = RootPaths::new();
    let mut root_sources: BTreeMap<String, BTreeMap<String, Source>> = BTreeMap::new();
    let mut roots = Roots::new();
    for (folder, pyproject) in &manifests {
        if workspace_of.contains_key(folder) {
            continue;
        }
        let Some(workspace) = &pyproject.tool.uv.workspace else {
            continue;
        };
        let found = folder::members(folder, folders, &workspace.members, &workspace.exclude)
            .map_err(|reason| {
                let path = folder::join(folder, MANIFEST);
                ExtensionError::new(format!("[tool.uv.workspace] in {path}: {reason}\n  fix: correct [tool.uv.workspace] in {path}"))
            })?;
        workspace_of.insert(folder.clone(), folder.clone());
        for member in found {
            workspace_of.entry(member).or_insert_with(|| folder.clone());
        }
        root_sources.insert(folder.clone(), pyproject.tool.uv.sources.clone());
        roots.insert(folder.clone(), pyproject.root_requirements());
        root_paths.insert(
            folder.clone(),
            pyproject
                .tool
                .uv
                .paths()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        );
    }
    let mut members = Vec::new();
    for (folder, pyproject) in manifests {
        let groups = pyproject.group_requirements();
        let own: Vec<(String, String)> = pyproject
            .paths()
            .into_iter()
            .map(|path| (folder.clone(), path.to_owned()))
            .collect();
        let Some(project) = pyproject.project else {
            continue;
        };
        let workspace = workspace_of
            .get(&folder)
            .cloned()
            .unwrap_or_else(|| folder.clone());
        let mut sources = BTreeMap::new();
        for (name, source) in root_sources.get(&workspace).into_iter().flatten() {
            sources.insert(
                pyproject::normalized(name),
                (workspace.clone(), source.clone()),
            );
        }
        for (name, source) in pyproject.tool.uv.sources {
            sources.insert(pyproject::normalized(&name), (folder.clone(), source));
        }
        let mut paths = own;
        if workspace != folder {
            for path in root_paths.get(&workspace).into_iter().flatten() {
                paths.push((workspace.clone(), path.clone()));
            }
        }
        members.push(Member {
            folder,
            workspace,
            project,
            groups,
            sources,
            paths,
        });
    }
    members.sort_by(|left, right| left.folder.cmp(&right.folder));
    Ok((members, roots, workspace_of))
}

impl Member {
    /// The normalized names that each table of the manifest requires.
    fn requirements(&self) -> Vec<String> {
        let mut requirements = self.project.requirements();
        requirements.extend(self.groups.iter().cloned());
        requirements
    }
}

/// The links of `member`: each requirement with a source that names another
/// project, each folder or file outside its folder that its manifest or the
/// settings of its workspace name, and `shared`, the paths that the `uv.toml`
/// of its workspace names. A path names its folder also when no project is
/// there, such as a folder that `ignore` hides, so the member still reads
/// its files. A workspace requirement that names no member that can be read
/// links to each member of the workspace whose manifest cannot be read,
/// since one of them can be the one it names. A link that only dependency
/// groups give is only for tests.
fn links(
    member: &Member,
    members: &[Member],
    unreadable: &[Unreadable],
    shared: &[String],
) -> Vec<FoundLink> {
    let from = folder::join(&member.folder, MANIFEST);
    let main: Vec<String> = member.project.requirements();
    let mut targets: BTreeMap<String, bool> = BTreeMap::new();
    for requirement in member.requirements() {
        let Some((written_in, source)) = member.sources.get(&requirement) else {
            continue;
        };
        let mut found: Vec<String> = Vec::new();
        if source.is_workspace() {
            let named: Vec<String> = members
                .iter()
                .filter(|other| {
                    other.workspace == member.workspace
                        && pyproject::normalized(&other.project.name) == requirement
                })
                .map(|other| other.folder.clone())
                .collect();
            if named.is_empty() {
                found.extend(
                    unreadable
                        .iter()
                        .filter(|each| each.workspace == member.workspace)
                        .map(|each| each.folder.clone()),
                );
            }
            found.extend(named);
        }
        found.extend(
            source
                .paths()
                .into_iter()
                .filter_map(|path| folder::resolve(written_in, path)),
        );
        let only_tests = !main.contains(&requirement);
        for target in found {
            *targets.entry(target).or_insert(only_tests) &= only_tests;
        }
    }
    let named = member
        .paths
        .iter()
        .filter_map(|(written_in, path)| folder::resolve(written_in, path))
        .chain(shared.iter().cloned())
        .filter(|path| !folder::inside(path, &member.folder));
    for path in named {
        targets.insert(path, false);
    }
    targets
        .into_iter()
        .filter(|(target, _)| *target != member.folder)
        .map(|(path, only_tests)| FoundLink {
            path,
            from: from.clone(),
            only_tests,
        })
        .collect()
}

/// The workspace at `path`, with the root files that it has. A workspace
/// that `shared` says has members in other folders holds the manifest of
/// each member as a stub.
fn workspace(sys: &dyn Sys, question: &FindQuestion, path: &str, shared: bool) -> Workspace {
    let files = Workspace::present(sys, &question.root, path, &ROOT_FILES);
    Workspace {
        path: path.to_owned(),
        lockfile: files
            .iter()
            .any(|file| file == LOCKFILE)
            .then(|| LOCKFILE.to_owned()),
        files,
        stub: if shared {
            vec![MANIFEST.to_owned()]
        } else {
            Vec::new()
        },
        empty: Vec::new(),
        keep: vec![KEEP.to_owned()],
        install: Some(if shared { INSTALL_ALL } else { INSTALL }.to_owned()),
        made: vec![".venv".to_owned()],
    }
}

fn depth(folder: &str) -> usize {
    if folder == "." {
        0
    } else {
        folder.matches('/').count() + 1
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_sys::sim::World;

    use super::*;

    fn answer(world: &mut World, folders: &[&str]) -> Result<FindAnswer, ExtensionError> {
        let question = FindQuestion {
            root: PathBuf::from("/work/acme"),
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
        };
        world
            .run(async |sys| find(sys, &question))
            .finished()
            .unwrap()
    }

    #[test]
    fn the_python_projects_of_acme_and_their_links_are_found() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/a/pyproject.toml",
            include_str!("../../../../examples/acme/a/pyproject.toml"),
        );
        files.write(
            "/work/acme/b/pyproject.toml",
            include_str!("../../../../examples/acme/b/pyproject.toml"),
        );
        files.write(
            "/work/acme/d/pyproject.toml",
            include_str!("../../../../examples/acme/d/pyproject.toml"),
        );
        let answer = answer(&mut world, &[".", "a", "b", "c", "d"]).unwrap();
        let found: Vec<(&str, &str, Vec<&str>)> = answer
            .projects
            .iter()
            .map(|project| {
                let needs = project
                    .needs
                    .iter()
                    .map(|link| link.from.as_str())
                    .collect();
                (project.path.as_str(), project.workspace.as_str(), needs)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("a", "a", vec!["a/pyproject.toml"]),
                ("b", "b", vec!["b/pyproject.toml"]),
                ("d", "d", vec![]),
            ]
        );
        assert_eq!(answer.projects[0].needs[0].path, "d");
        assert_eq!(answer.workspaces.len(), 3);
        assert_eq!(answer.workspaces[0].files, ["pyproject.toml"]);
        assert_eq!(answer.workspaces[0].lockfile, None);
        assert!(answer.workspaces[0].stub.is_empty());
        assert_eq!(
            answer.workspaces[0].install.as_deref(),
            Some("uv sync --frozen")
        );
        assert_eq!(
            answer.read,
            ["a/pyproject.toml", "b/pyproject.toml", "d/pyproject.toml"]
        );
    }

    #[test]
    fn workspace_members_link_by_name() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/pyproject.toml",
            "[tool.uv.workspace]\nmembers = [\"packages/*\"]\n\n[tool.uv.sources]\nmodels = { workspace = true }\n",
        );
        files.write("/work/acme/uv.lock", "version = 1\n");
        files.write(
            "/work/acme/packages/api/pyproject.toml",
            "[project]\nname = \"api\"\ndependencies = [\"Models>=1\", \"httpx\"]\n",
        );
        files.write(
            "/work/acme/packages/models/pyproject.toml",
            "[project]\nname = \"models\"\n",
        );
        let answer = answer(
            &mut world,
            &[".", "packages", "packages/api", "packages/models"],
        )
        .unwrap();
        assert_eq!(answer.projects.len(), 2);
        assert_eq!(answer.projects[0].workspace, ".");
        assert_eq!(answer.projects[0].needs[0].path, "packages/models");
        assert_eq!(answer.workspaces[0].files, ["pyproject.toml", "uv.lock"]);
        assert_eq!(answer.workspaces[0].lockfile.as_deref(), Some("uv.lock"));
        assert_eq!(answer.workspaces[0].stub, ["pyproject.toml"]);
        assert_eq!(
            answer.read,
            [
                "packages/api/pyproject.toml",
                "packages/models/pyproject.toml",
                "pyproject.toml",
                "uv.lock"
            ]
        );
    }

    #[test]
    fn a_link_in_any_table_of_the_manifest_is_a_link() {
        for table in [
            "dependencies = [\"models\"]",
            "optional-dependencies = { extra = [\"models\"] }",
            "\n[dependency-groups]\ndev = [\"models\"]",
            "\n[tool.uv]\ndev-dependencies = [\"models\"]",
        ] {
            let mut world = World::new(1);
            let files = world.files_mut();
            files.write(
                "/work/acme/pyproject.toml",
                "[tool.uv.workspace]\nmembers = [\"packages/*\"]\n",
            );
            files.write(
                "/work/acme/packages/api/pyproject.toml",
                format!(
                    "[project]\nname = \"api\"\n{table}\n\n[tool.uv.sources]\nmodels = {{ workspace = true }}\n"
                ),
            );
            files.write(
                "/work/acme/packages/models/pyproject.toml",
                "[project]\nname = \"models\"\n",
            );
            let answer = answer(
                &mut world,
                &[".", "packages", "packages/api", "packages/models"],
            )
            .unwrap();
            let needs: Vec<&str> = answer.projects[0]
                .needs
                .iter()
                .map(|link| link.path.as_str())
                .collect();
            assert_eq!(needs, ["packages/models"], "{table}");
        }
    }

    /// A manifest that is not TOML fails its own project, with the fix.
    /// A member that names it in the workspace links to it, and the other
    /// members are found as always.
    #[test]
    fn a_manifest_that_is_not_toml_fails_only_its_project() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/pyproject.toml",
            "[tool.uv.workspace]\nmembers = [\"packages/*\"]\n",
        );
        files.write("/work/acme/packages/broken/pyproject.toml", "[project\n");
        files.write(
            "/work/acme/packages/api/pyproject.toml",
            "[project]\nname = \"api\"\ndependencies = [\"models\"]\n\n[tool.uv.sources]\nmodels = { workspace = true }\n",
        );
        files.write(
            "/work/acme/packages/other/pyproject.toml",
            "[project]\nname = \"other\"\n",
        );
        let answer = answer(
            &mut world,
            &[
                ".",
                "packages",
                "packages/api",
                "packages/broken",
                "packages/other",
            ],
        )
        .unwrap();
        let found: Vec<(&str, &str, Vec<&str>, bool)> = answer
            .projects
            .iter()
            .map(|project| {
                let needs = project
                    .needs
                    .iter()
                    .map(|link| link.path.as_str())
                    .collect();
                (
                    project.path.as_str(),
                    project.workspace.as_str(),
                    needs,
                    project.failure.is_some(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("packages/api", ".", vec!["packages/broken"], false),
                ("packages/other", ".", vec![], false),
                ("packages/broken", ".", vec![], true),
            ]
        );
        let failure = answer.projects[2].failure.as_ref().unwrap();
        assert!(
            failure
                .error
                .starts_with("packages/broken/pyproject.toml cannot be read"),
            "{failure}"
        );
        assert_eq!(failure.fix, "correct packages/broken/pyproject.toml");
        assert!(
            answer
                .read
                .contains(&"packages/broken/pyproject.toml".to_owned())
        );
    }

    /// The files of the uv workspace `ml` of the large fixture.
    const LARGE: [(&str, &str); 9] = [
        (
            "ml/pyproject.toml",
            include_str!("../../../cli/tests/fixtures/large/tree/ml/pyproject.toml"),
        ),
        (
            "ml/uv.lock",
            include_str!("../../../cli/tests/fixtures/large/tree/ml/uv.lock"),
        ),
        (
            "ml/.python-version",
            include_str!("../../../cli/tests/fixtures/large/tree/ml/.python-version"),
        ),
        (
            "ml/packages/common/pyproject.toml",
            include_str!(
                "../../../cli/tests/fixtures/large/tree/ml/packages/common/pyproject.toml"
            ),
        ),
        (
            "ml/packages/datasets/pyproject.toml",
            include_str!(
                "../../../cli/tests/fixtures/large/tree/ml/packages/datasets/pyproject.toml"
            ),
        ),
        (
            "ml/packages/eval/pyproject.toml",
            include_str!("../../../cli/tests/fixtures/large/tree/ml/packages/eval/pyproject.toml"),
        ),
        (
            "ml/packages/features/pyproject.toml",
            include_str!(
                "../../../cli/tests/fixtures/large/tree/ml/packages/features/pyproject.toml"
            ),
        ),
        (
            "ml/packages/serve/pyproject.toml",
            include_str!("../../../cli/tests/fixtures/large/tree/ml/packages/serve/pyproject.toml"),
        ),
        (
            "ml/packages/train/pyproject.toml",
            include_str!("../../../cli/tests/fixtures/large/tree/ml/packages/train/pyproject.toml"),
        ),
    ];

    const LARGE_FOLDERS: [&str; 9] = [
        ".",
        "ml",
        "ml/packages",
        "ml/packages/common",
        "ml/packages/datasets",
        "ml/packages/eval",
        "ml/packages/features",
        "ml/packages/serve",
        "ml/packages/train",
    ];

    /// The answer for the large fixture, with `change` applied to its
    /// `uv.lock`.
    fn large(change: impl Fn(&str) -> String) -> FindAnswer {
        let mut world = World::new(1);
        for (path, text) in LARGE {
            let text = if path.ends_with("uv.lock") {
                change(text)
            } else {
                text.to_owned()
            };
            world.files_mut().write(format!("/work/acme/{path}"), text);
        }
        answer(&mut world, &LARGE_FOLDERS).unwrap()
    }

    fn locked(answer: &FindAnswer) -> BTreeMap<&str, Option<&str>> {
        answer
            .projects
            .iter()
            .map(|project| (project.path.as_str(), project.locked.as_deref()))
            .collect()
    }

    #[test]
    fn the_members_of_the_large_fixture_are_projects_of_one_workspace() {
        let answer = large(str::to_owned);
        let found: Vec<(&str, Vec<&str>)> = answer
            .projects
            .iter()
            .map(|project| {
                assert_eq!(project.workspace, "ml");
                assert!(project.locked.is_some(), "{}", project.path);
                let needs = project
                    .needs
                    .iter()
                    .map(|link| link.path.as_str())
                    .collect();
                (project.path.as_str(), needs)
            })
            .collect();
        assert_eq!(
            found,
            [
                ("ml/packages/common", vec![]),
                ("ml/packages/datasets", vec!["ml/packages/common"]),
                (
                    "ml/packages/eval",
                    vec!["ml/packages/datasets", "ml/packages/train"]
                ),
                (
                    "ml/packages/features",
                    vec!["ml/packages/common", "ml/packages/datasets"]
                ),
                (
                    "ml/packages/serve",
                    vec!["ml/packages/common", "ml/packages/features"]
                ),
                (
                    "ml/packages/train",
                    vec!["ml/packages/datasets", "ml/packages/features"]
                ),
            ]
        );
        let workspace = &answer.workspaces[..];
        assert_eq!(workspace.len(), 1);
        assert_eq!(workspace[0].path, "ml");
        assert_eq!(
            workspace[0].files,
            ["pyproject.toml", "uv.lock", ".python-version"]
        );
        assert_eq!(workspace[0].lockfile.as_deref(), Some("uv.lock"));
        assert_eq!(workspace[0].stub, ["pyproject.toml"]);
        assert_eq!(workspace[0].keep, ["~/.cache/uv"]);
        assert_eq!(
            workspace[0].install.as_deref(),
            Some("uv sync --frozen --all-packages")
        );
        assert_eq!(workspace[0].made, [".venv"]);
        assert!(answer.read.contains(&"ml/uv.lock".to_owned()));
    }

    #[test]
    fn a_bump_in_the_lock_changes_only_the_projects_that_reach_the_package() {
        let before = large(str::to_owned);
        let after = large(|lock| lock.replace("dcc29d0a", "00000000"));
        let changed: Vec<&str> = locked(&before)
            .into_iter()
            .zip(locked(&after))
            .filter(|((_, old), (_, new))| old != new)
            .map(|((path, _), _)| path)
            .collect();
        assert_eq!(changed, ["ml/packages/eval", "ml/packages/train"], "gradix");
        let after = large(|lock| lock.replace("44a381ab", "00000000"));
        let changed = locked(&before)
            .into_iter()
            .zip(locked(&after))
            .filter(|((_, old), (_, new))| old != new)
            .count();
        assert_eq!(changed, 6, "checkit, of the group dev of the root");
    }

    #[test]
    fn a_lock_that_cannot_tell_leaves_every_project_without_locked() {
        for change in [
            |lock: &str| lock.replace("version = 1\n", "version = 9\n"),
            |lock: &str| lock.replace("{ name = \"gradix\" }", "{ name = \"gone\" }"),
        ] {
            let answer = large(change);
            let train = &answer.projects[5];
            assert_eq!(train.path, "ml/packages/train");
            assert_eq!(train.locked, None);
        }
    }

    #[test]
    fn an_excluded_folder_is_its_own_workspace() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/pyproject.toml",
            "[tool.uv.workspace]\nmembers = [\"packages/*\"]\nexclude = [\"packages/legacy\"]\n",
        );
        files.write(
            "/work/acme/packages/api/pyproject.toml",
            "[project]\nname = \"api\"\n",
        );
        files.write(
            "/work/acme/packages/legacy/pyproject.toml",
            "[project]\nname = \"legacy\"\n",
        );
        files.write("/work/acme/packages/legacy/uv.lock", "version = 1\n");
        let answer = answer(
            &mut world,
            &[".", "packages", "packages/api", "packages/legacy"],
        )
        .unwrap();
        let workspaces: Vec<(&str, &str)> = answer
            .projects
            .iter()
            .map(|project| (project.path.as_str(), project.workspace.as_str()))
            .collect();
        assert_eq!(
            workspaces,
            [
                ("packages/api", "."),
                ("packages/legacy", "packages/legacy")
            ]
        );
        assert_eq!(
            answer.workspaces[1].install.as_deref(),
            Some("uv sync --frozen")
        );
        assert_eq!(
            answer.projects[1].locked, None,
            "no entry of legacy in its lock"
        );
    }

    #[test]
    fn a_path_to_a_folder_that_is_no_project_is_still_a_link() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/a/pyproject.toml",
            "[project]\nname = \"a\"\ndependencies = [\"d\", \"e\"]\n\n[tool.uv.sources]\nd = { path = \"../d\" }\ne = { path = \"../e\", editable = true }\n",
        );
        files.write("/work/acme/d/pyproject.toml", "[project]\nname = \"d\"\n");
        files.write("/work/acme/e/pyproject.toml", "[build-system]\n");
        let answer = answer(&mut world, &[".", "a", "e"]).unwrap();
        let needs: Vec<(&str, &str)> = answer.projects[0]
            .needs
            .iter()
            .map(|link| (link.path.as_str(), link.from.as_str()))
            .collect();
        assert_eq!(
            needs,
            [("d", "a/pyproject.toml"), ("e", "a/pyproject.toml")],
            "d is hidden from the question, and e has no [project]"
        );
    }

    #[test]
    fn the_answer_names_the_root_folder_and_the_lockfile_of_a_workspace() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/py/pyproject.toml",
            "[tool.uv.workspace]\nmembers = [\"packages/*\"]\n",
        );
        files.write("/work/acme/py/uv.lock", "version = 1\n");
        files.write("/work/acme/py/ruff.toml", "line-length = 100\n");
        files.write("/work/acme/py/conftest.py", "");
        files.write(
            "/work/acme/py/packages/api/pyproject.toml",
            "[project]\nname = \"api\"\n",
        );
        let answer = answer(&mut world, &[".", "py", "py/packages", "py/packages/api"]).unwrap();
        assert_eq!(answer.projects[0].workspace, "py");
        assert_eq!(answer.workspaces.len(), 1);
        assert_eq!(answer.workspaces[0].path, "py");
        assert_eq!(answer.workspaces[0].lockfile.as_deref(), Some("uv.lock"));
        assert!(answer.read.contains(&"py/uv.lock".to_owned()));
    }

    /// The folders that `a` needs when the folders of `hidden` are left out
    /// of the question, as `ignore` and git do.
    fn needs_of_a(world: &mut World, all: &[&str], hidden: &[&str]) -> Vec<String> {
        let folders: Vec<&str> = all
            .iter()
            .copied()
            .filter(|folder| !hidden.iter().any(|hidden| folder::inside(folder, hidden)))
            .collect();
        let answer = answer(world, &folders).unwrap();
        let a = answer
            .projects
            .iter()
            .find(|project| project.path == "a")
            .unwrap();
        a.needs.iter().map(|link| link.path.clone()).collect()
    }

    #[test]
    fn the_settings_of_the_workspace_root_and_uv_toml_name_links_of_each_member() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/pyproject.toml",
            "[tool.uv.workspace]\nmembers = [\"a\"]\n\n[tool.uv]\nconstraint-dependencies = [\"c @ file:///${PROJECT_ROOT}/vendor/c\"]\n",
        );
        files.write(
            "/work/acme/uv.toml",
            "find-links = [\"wheels\"]\n\n[[index]]\nurl = \"https://example.com/simple\"\n",
        );
        files.write(
            "/work/acme/a/pyproject.toml",
            "[project]\nname = \"a\"\nreadme = \"README.md\"\nlicense = { file = \"../LICENSE\" }\n",
        );
        let needs = needs_of_a(
            &mut world,
            &[".", "a", "vendor", "vendor/c", "wheels"],
            &["vendor", "wheels"],
        );
        assert_eq!(needs, ["LICENSE", "vendor/c", "wheels"]);
    }

    /// The cases that each language extension holds for a link: to a
    /// project, to a project in a folder that `ignore` hides, to a folder
    /// that is no project, and to a folder outside the repository. The
    /// extensions of Cargo and npm hold the same list.
    #[test]
    fn a_link_is_kept_whatever_folder_it_names_and_dropped_only_outside_the_repository() {
        urepo_sys::sim::check(|world| {
            let mut draw = world.seed().wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            let mut next = |below: u64| {
                draw ^= draw << 13;
                draw ^= draw >> 7;
                draw ^= draw << 17;
                draw % below
            };
            let names = ["b", "c", "d", "e"];
            let mut world = World::new(1);
            let mut hidden: Vec<&str> = Vec::new();
            let mut expected: Vec<String> = Vec::new();
            let mut requirements: Vec<String> = Vec::new();
            let mut sources = String::new();
            for name in names {
                match next(4) {
                    0 => {}
                    kind => {
                        requirements.push(format!("\"{name}\""));
                        sources.push_str(&format!(
                            "{name} = {{ path = \"../{name}\", editable = true }}\n"
                        ));
                        expected.push(name.to_owned());
                        if kind != 3 {
                            world.files_mut().write(
                                format!("/work/acme/{name}/pyproject.toml"),
                                format!("[project]\nname = \"{name}\"\n"),
                            );
                        }
                        if kind == 2 {
                            hidden.push(name);
                        }
                    }
                }
            }
            if next(2) == 0 {
                requirements.push("\"outside\"".to_owned());
                sources.push_str("outside = { path = \"../../outside\" }\n");
            }
            world.files_mut().write(
                "/work/acme/a/pyproject.toml",
                format!(
                    "[project]\nname = \"a\"\ndependencies = [{}]\n\n[tool.uv.sources]\n{sources}",
                    requirements.join(", ")
                ),
            );
            let mut all = vec![".", "a"];
            all.extend(names);
            assert_eq!(needs_of_a(&mut world, &all, &hidden), expected);
        });
    }

    #[test]
    fn a_link_that_only_dependency_groups_give_is_only_for_tests() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/a/pyproject.toml",
            "[project]\nname = \"a\"\ndependencies = [\"b\"]\n\n[dependency-groups]\ndev = [\"b\", \"c\"]\n\n[tool.uv.sources]\nb = { path = \"../b\" }\nc = { path = \"../c\" }\n",
        );
        files.write("/work/acme/b/pyproject.toml", "[project]\nname = \"b\"\n");
        files.write("/work/acme/c/pyproject.toml", "[project]\nname = \"c\"\n");
        let answer = answer(&mut world, &[".", "a", "b", "c"]).unwrap();
        let kinds: Vec<(&str, bool)> = answer.projects[0]
            .needs
            .iter()
            .map(|link| (link.path.as_str(), link.only_tests))
            .collect();
        assert_eq!(kinds, [("b", false), ("c", true)]);
    }
}
