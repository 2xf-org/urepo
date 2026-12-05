//! The question `find`: the npm projects of a repository, and their links.

use std::collections::BTreeMap;

use urepo_api::path as folder;
use urepo_api::{ExtensionError, FindAnswer, FindQuestion, FoundLink, FoundProject, Workspace};
use urepo_sys::Sys;

use crate::package::{MANIFEST, Package};

/// The root files of a workspace that a build needs, when they are there.
const ROOT_FILES: [&str; 3] = ["package.json", "package-lock.json", ".npmrc"];

/// The lockfile of a workspace.
const LOCKFILE: &str = "package-lock.json";

/// The folder that keeps the downloads of npm between CI runs.
const KEEP: &str = "~/.npm";

/// A project, with the workspace that holds it.
struct Member {
    folder: String,
    workspace: String,
    package: Package,
}

/// Answers `find` for the folders of `question`.
pub(crate) fn find(sys: &dyn Sys, question: &FindQuestion) -> Result<FindAnswer, ExtensionError> {
    let mut packages: Vec<(String, Package)> = Vec::new();
    let mut read = Vec::new();
    for folder in &question.folders {
        let path = folder::join(folder, MANIFEST);
        if let Some(package) = Package::read(sys, &question.root, &path)? {
            read.push(path);
            packages.push((folder.clone(), package));
        }
    }
    let mut workspace_of: BTreeMap<String, String> = BTreeMap::new();
    let mut roots: Vec<String> = Vec::new();
    for (folder, package) in &packages {
        let Some(workspaces) = &package.workspaces else {
            continue;
        };
        let members = folder::members(folder, &question.folders, workspaces.globs(), &[]).map_err(
            |reason| {
                let path = folder::join(folder, MANIFEST);
                ExtensionError::new(format!(
                    "workspaces in {path}: {reason}\n  fix: correct workspaces in {path}"
                ))
            },
        )?;
        roots.push(folder.clone());
        for member in members {
            workspace_of.entry(member).or_insert_with(|| folder.clone());
        }
    }
    let members: Vec<Member> = packages
        .into_iter()
        .filter(|(folder, _)| !roots.contains(folder))
        .map(|(folder, package)| Member {
            workspace: workspace_of
                .get(&folder)
                .cloned()
                .unwrap_or_else(|| folder.clone()),
            folder,
            package,
        })
        .collect();
    let mut workspaces: BTreeMap<String, Workspace> = BTreeMap::new();
    for member in &members {
        workspaces
            .entry(member.workspace.clone())
            .or_insert_with(|| workspace(sys, question, &member.workspace, &member.folder));
    }
    for workspace in workspaces.values() {
        if workspace
            .files
            .iter()
            .any(|file| file == "package-lock.json")
        {
            read.push(folder::join(&workspace.path, "package-lock.json"));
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

/// The links of `member`: a dependency on another member of its workspace,
/// or a `file:` dependency on a project.
fn links(member: &Member, members: &[Member]) -> Vec<FoundLink> {
    let from = folder::join(&member.folder, MANIFEST);
    let mut links: Vec<FoundLink> = Vec::new();
    for (name, wanted) in member.package.every_dependency() {
        let target = match wanted.strip_prefix("file:") {
            Some(path) => folder::resolve(&member.folder, path)
                .and_then(|target| members.iter().find(|other| other.folder == target)),
            None => members.iter().find(|other| {
                other.package.name.as_ref() == Some(name)
                    && other.workspace == member.workspace
                    && member.workspace != member.folder
            }),
        };
        if let Some(target) = target
            && target.folder != member.folder
            && !links.iter().any(|link| link.path == target.folder)
        {
            links.push(FoundLink {
                path: target.folder.clone(),
                from: from.clone(),
            });
        }
    }
    links.sort_by(|left, right| left.path.cmp(&right.path));
    links
}

/// The workspace at `path`, with the root files that it has. A project that
/// is its own workspace has the root files of its own folder.
fn workspace(sys: &dyn Sys, question: &FindQuestion, path: &str, member: &str) -> Workspace {
    let files: Vec<String> = ROOT_FILES
        .iter()
        .filter(|file| {
            let full = question.root.join(folder::join(path, file));
            sys.metadata(&full).is_ok_and(|metadata| metadata.is_some())
        })
        .map(|file| (*file).to_owned())
        .collect();
    let stub = if path == member {
        Vec::new()
    } else {
        vec![MANIFEST.to_owned()]
    };
    let locked = files.iter().any(|file| file == LOCKFILE);
    Workspace {
        path: path.to_owned(),
        lockfile: locked.then(|| LOCKFILE.to_owned()),
        files,
        stub,
        empty: Vec::new(),
        keep: vec![KEEP.to_owned()],
        install: Some(if locked { "npm ci" } else { "npm install" }.to_owned()),
        made: vec!["node_modules".to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_api::{Language, TasksQuestion};
    use urepo_sys::sim::World;

    use super::*;
    use crate::Npm;

    fn question(folders: &[&str]) -> FindQuestion {
        FindQuestion {
            root: PathBuf::from("/work/acme"),
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
        }
    }

    #[test]
    fn c_of_acme_is_a_project_with_a_task_for_each_script() {
        let mut world = World::new(1);
        world.files_mut().write(
            "/work/acme/c/package.json",
            include_str!("../../../../examples/acme/c/package.json"),
        );
        let (answer, tasks) = world
            .run(async |sys| {
                let answer = find(sys, &question(&[".", "a", "c"])).unwrap();
                let tasks = Npm
                    .tasks(
                        sys,
                        &TasksQuestion {
                            root: PathBuf::from("/work/acme"),
                            project: answer.projects[0].clone(),
                        },
                    )
                    .await
                    .unwrap();
                (answer, tasks)
            })
            .finished()
            .unwrap();
        assert_eq!(answer.projects.len(), 1);
        assert_eq!(answer.projects[0].path, "c");
        assert_eq!(answer.workspaces[0].install.as_deref(), Some("npm install"));
        assert!(answer.projects[0].needs.is_empty());
        assert_eq!(answer.read, ["c/package.json"]);
        let tasks: Vec<(&str, &str, String, String)> = tasks
            .tasks
            .iter()
            .map(|task| {
                (
                    task.name.as_str(),
                    task.run[0].as_str(),
                    task.after.join(" "),
                    task.outputs.join(" "),
                )
            })
            .collect();
        let shown = |name, run, after: &str, outputs: &str| {
            (name, run, after.to_owned(), outputs.to_owned())
        };
        assert_eq!(
            tasks,
            [
                shown("build", "npm run build", "^build", "dist"),
                shown("dev", "npm run dev", "", ""),
                shown("lint", "npm run lint", "", ""),
                shown("test", "npm run test", "^test", ""),
            ]
        );
    }

    #[test]
    fn members_of_a_workspace_link_by_name() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/package.json",
            r#"{"private": true, "workspaces": ["apps/*", "libs/*"]}"#,
        );
        files.write("/work/acme/package-lock.json", "{}");
        files.write(
            "/work/acme/apps/web/package.json",
            r#"{"name": "@acme/web", "dependencies": {"@acme/ui": "*", "react": "19"}}"#,
        );
        files.write("/work/acme/libs/ui/package.json", r#"{"name": "@acme/ui"}"#);
        let answer = world
            .run(async |sys| {
                find(
                    sys,
                    &question(&[".", "apps", "apps/web", "libs", "libs/ui"]),
                )
            })
            .finished()
            .unwrap()
            .unwrap();
        let paths: Vec<&str> = answer
            .projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        assert_eq!(paths, ["apps/web", "libs/ui"]);
        assert_eq!(answer.projects[0].needs[0].path, "libs/ui");
        assert_eq!(answer.projects[0].workspace, ".");
        assert_eq!(
            answer.workspaces[0].files,
            ["package.json", "package-lock.json"]
        );
        assert_eq!(answer.workspaces[0].stub, ["package.json"]);
        assert_eq!(
            answer.workspaces[0].lockfile.as_deref(),
            Some("package-lock.json")
        );
        assert_eq!(answer.workspaces[0].install.as_deref(), Some("npm ci"));
    }

    #[test]
    fn a_project_links_by_file() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/apps/site.org/package.json",
            r#"{"name": "site", "dependencies": {"@acme/design": "file:../../libs/design"}}"#,
        );
        files.write(
            "/work/acme/libs/design/package.json",
            r#"{"name": "@acme/design"}"#,
        );
        let answer = world
            .run(async |sys| {
                find(
                    sys,
                    &question(&[".", "apps", "apps/site.org", "libs", "libs/design"]),
                )
            })
            .finished()
            .unwrap()
            .unwrap();
        assert_eq!(answer.projects[0].path, "apps/site.org");
        assert_eq!(answer.projects[0].needs[0].path, "libs/design");
    }
}
