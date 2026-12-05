//! The question `find`: the uv projects of a repository, and their links.

use std::collections::BTreeMap;

use urepo_api::path as folder;
use urepo_api::{ExtensionError, FindAnswer, FindQuestion, FoundLink, FoundProject, Workspace};
use urepo_sys::{Error, Sys};

use crate::pyproject::{self, Pyproject, PythonProject, Source};

/// The manifest of a project.
const MANIFEST: &str = "pyproject.toml";

/// The root files of a workspace that a build needs, when they are there.
const ROOT_FILES: [&str; 4] = ["pyproject.toml", "uv.lock", ".python-version", "uv.toml"];

/// The lockfile of a workspace.
const LOCKFILE: &str = "uv.lock";

/// The command that installs the dependencies of a workspace.
const INSTALL: &str = "uv sync --frozen";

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
}

/// Answers `find` for the folders of `question`.
pub(crate) fn find(sys: &dyn Sys, question: &FindQuestion) -> Result<FindAnswer, ExtensionError> {
    let mut manifests: Vec<(String, Pyproject)> = Vec::new();
    let mut read = Vec::new();
    let mut folders = question.folders.clone();
    folders.sort_by_key(|folder| (depth(folder), folder.clone()));
    for folder in &folders {
        let path = folder::join(folder, MANIFEST);
        let bytes = match sys.read(&question.root.join(&path)) {
            Ok(bytes) => bytes,
            Err(Error::NotFound { .. }) => continue,
            Err(error) => return Err(ExtensionError::new(error.to_string())),
        };
        let text = String::from_utf8_lossy(&bytes);
        let pyproject: Pyproject = toml_edit::de::from_str(&text).map_err(|error| {
            ExtensionError::new(format!(
                "{path} cannot be read: {error}\n  fix: correct {path}"
            ))
        })?;
        read.push(path);
        manifests.push((folder.clone(), pyproject));
    }
    let members = members(&question.folders, manifests)?;
    let mut workspaces: BTreeMap<String, Workspace> = BTreeMap::new();
    for member in &members {
        let shared = members
            .iter()
            .any(|other| other.workspace == member.workspace && other.folder != member.workspace);
        workspaces
            .entry(member.workspace.clone())
            .or_insert_with(|| workspace(sys, question, &member.workspace, shared));
    }
    for workspace in workspaces.values() {
        if workspace.files.iter().any(|file| file == "uv.lock") {
            read.push(folder::join(&workspace.path, "uv.lock"));
        }
    }
    read.sort();
    let projects = members
        .iter()
        .map(|member| FoundProject {
            path: member.folder.clone(),
            workspace: member.workspace.clone(),
            needs: links(member, &members),
            locked: None,
        })
        .collect();
    Ok(FindAnswer {
        workspaces: workspaces.into_values().collect(),
        projects,
        read,
    })
}

/// The projects of `manifests`, shallow folders first, each with its
/// workspace.
fn members(
    folders: &[String],
    manifests: Vec<(String, Pyproject)>,
) -> Result<Vec<Member>, ExtensionError> {
    let mut workspace_of: BTreeMap<String, String> = BTreeMap::new();
    let mut root_sources: BTreeMap<String, BTreeMap<String, Source>> = BTreeMap::new();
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
    }
    let mut members = Vec::new();
    for (folder, pyproject) in manifests {
        let groups = pyproject.group_requirements();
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
        members.push(Member {
            folder,
            workspace,
            project,
            groups,
            sources,
        });
    }
    members.sort_by(|left, right| left.folder.cmp(&right.folder));
    Ok(members)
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
/// project.
fn links(member: &Member, members: &[Member]) -> Vec<FoundLink> {
    let from = folder::join(&member.folder, MANIFEST);
    let mut links: Vec<FoundLink> = Vec::new();
    for requirement in member.requirements() {
        let Some((written_in, source)) = member.sources.get(&requirement) else {
            continue;
        };
        let mut targets: Vec<&Member> = Vec::new();
        if source.is_workspace() {
            targets.extend(members.iter().filter(|other| {
                other.workspace == member.workspace
                    && pyproject::normalized(&other.project.name) == requirement
            }));
        }
        for path in source.paths() {
            if let Some(target) = folder::resolve(written_in, path) {
                targets.extend(members.iter().filter(|other| other.folder == target));
            }
        }
        for target in targets {
            let path = &target.folder;
            if target.folder != member.folder && !links.iter().any(|link| &link.path == path) {
                links.push(FoundLink {
                    path: path.clone(),
                    from: from.clone(),
                });
            }
        }
    }
    links.sort_by(|left, right| left.path.cmp(&right.path));
    links
}

/// The workspace at `path`, with the root files that it has. A workspace
/// that `shared` says has members in other folders holds the manifest of
/// each member as a stub.
fn workspace(sys: &dyn Sys, question: &FindQuestion, path: &str, shared: bool) -> Workspace {
    let files: Vec<String> = ROOT_FILES
        .iter()
        .filter(|file| {
            let full = question.root.join(folder::join(path, file));
            sys.metadata(&full).is_ok_and(|metadata| metadata.is_some())
        })
        .map(|file| (*file).to_owned())
        .collect();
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
        keep: vec![KEEP.to_owned()],
        install: Some(INSTALL.to_owned()),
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

    #[test]
    fn a_manifest_that_is_not_toml_names_its_file() {
        let mut world = World::new(1);
        world
            .files_mut()
            .write("/work/acme/a/pyproject.toml", "[project\n");
        let error = answer(&mut world, &[".", "a"]).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("a/pyproject.toml cannot be read"),
            "{error}"
        );
    }
}
