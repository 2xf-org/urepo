//! The question `find`: the projects of the npm, pnpm, Yarn, and Bun
//! workspaces of a repository, their links, and their locked packages.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_api::path as folder;
use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundLink, FoundProject, ManifestFailure, Workspace,
};
use urepo_sys::Sys;

use crate::locked::Lockfile;
use crate::manager::{self, Berry, Manager, PNPM_WORKSPACE, YARNRC};
use crate::package::{MANIFEST, Package};
use crate::tree;

/// The folder that an install makes, unless Yarn 2 makes `.pnp.cjs`.
const NODE_MODULES: &str = "node_modules";

/// The protocols of a dependency on a folder.
const FOLDER_PROTOCOLS: [&str; 3] = ["file:", "link:", "portal:"];

/// A project, with the workspace that holds it.
struct Member {
    folder: String,
    workspace: String,
    package: Package,
}

/// A folder whose `package.json` cannot be read, with its workspace.
struct Unreadable {
    folder: String,
    workspace: String,
    failure: ManifestFailure,
}

/// The globs of the members of a workspace.
struct Globs {
    members: Vec<String>,
    exclude: Vec<String>,
    from: String,
}

/// Answers `find` for the folders of `question`. A manifest that cannot be
/// read gives a project with its failure, and no links.
pub(crate) fn find(sys: &dyn Sys, question: &FindQuestion) -> Result<FindAnswer, ExtensionError> {
    let root = &question.root;
    let mut packages: BTreeMap<String, Package> = BTreeMap::new();
    let mut failures: BTreeMap<String, ManifestFailure> = BTreeMap::new();
    let mut read = Vec::new();
    for folder in &question.folders {
        let path = folder::join(folder, MANIFEST);
        match Package::read(sys, root, &path) {
            Ok(Some(package)) => {
                read.push(path);
                packages.insert(folder.clone(), package);
            }
            Ok(None) => {}
            Err(error) => {
                read.push(path);
                let failure = ManifestFailure::from_message(&error.to_string());
                failures.insert(folder.clone(), failure);
            }
        }
    }
    let mut workspace_of: BTreeMap<String, String> = BTreeMap::new();
    let mut roots: Vec<String> = Vec::new();
    for folder in &question.folders {
        let Some(globs) = globs(sys, root, folder, packages.get(folder), &mut read)? else {
            continue;
        };
        let members = folder::members(folder, &question.folders, &globs.members, &globs.exclude)
            .map_err(|reason| {
                let from = &globs.from;
                ExtensionError::new(format!(
                    "the members in {from}: {reason}\n  fix: correct the members in {from}"
                ))
            })?;
        roots.push(folder.clone());
        for member in members {
            workspace_of.entry(member).or_insert_with(|| folder.clone());
        }
    }
    let members: Vec<Member> = packages
        .iter()
        .filter(|(folder, _)| !roots.contains(folder))
        .map(|(folder, package)| Member {
            workspace: workspace_of
                .get(folder)
                .cloned()
                .unwrap_or_else(|| folder.clone()),
            folder: folder.clone(),
            package: package.clone(),
        })
        .collect();
    let unreadable: Vec<Unreadable> = failures
        .into_iter()
        .filter(|(folder, _)| !roots.contains(folder))
        .map(|(folder, failure)| Unreadable {
            workspace: workspace_of
                .get(&folder)
                .cloned()
                .unwrap_or_else(|| folder.clone()),
            folder,
            failure,
        })
        .collect();
    let mut workspaces: BTreeMap<String, (Workspace, Option<Lockfile>)> = BTreeMap::new();
    let placed = members
        .iter()
        .map(|member| &member.workspace)
        .chain(unreadable.iter().map(|each| &each.workspace));
    for workspace_path in placed {
        if !workspaces.contains_key(workspace_path) {
            let found = workspace(
                sys,
                root,
                workspace_path,
                packages.get(workspace_path),
                roots.contains(workspace_path),
                &mut read,
            );
            workspaces.insert(workspace_path.clone(), found);
        }
    }
    read.sort();
    read.dedup();
    let projects = members
        .iter()
        .map(|member| FoundProject {
            path: member.folder.clone(),
            workspace: member.workspace.clone(),
            needs: links(member, &members, &unreadable),
            locked: workspaces
                .get(&member.workspace)
                .and_then(|(_, lockfile)| lockfile.as_ref())
                .and_then(|lockfile| {
                    lockfile.fingerprint(
                        folder::below(&member.folder, &member.workspace).unwrap_or("."),
                    )
                }),
            failure: None,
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
        workspaces: workspaces
            .into_values()
            .map(|(workspace, _)| workspace)
            .collect(),
        projects,
        read,
    })
}

/// The globs of the members of the workspace in `path`: `packages` of its
/// `pnpm-workspace.yaml`, or else `workspaces` of its `package.json`. A glob
/// with a leading `!` leaves folders out. `None` when `path` is no root of a
/// workspace.
fn globs(
    sys: &dyn Sys,
    root: &Path,
    path: &str,
    package: Option<&Package>,
    read: &mut Vec<String>,
) -> Result<Option<Globs>, ExtensionError> {
    let pnpm = folder::join(path, PNPM_WORKSPACE);
    let listed = match text(sys, root, &pnpm)? {
        Some(text) => {
            read.push(pnpm.clone());
            tree::find(&tree::parse(&text), "packages")
                .map(tree::items)
                .filter(|items| !items.is_empty())
                .map(|items| (items, pnpm))
        }
        None => None,
    };
    let listed = listed.or_else(|| {
        let workspaces = package?.workspaces.as_ref()?;
        Some((workspaces.globs().to_vec(), folder::join(path, MANIFEST)))
    });
    Ok(listed.map(|(items, from)| {
        let (exclude, members): (Vec<String>, Vec<String>) =
            items.into_iter().partition(|item| item.starts_with('!'));
        Globs {
            members,
            exclude: exclude
                .into_iter()
                .map(|item| item.trim_start_matches('!').to_owned())
                .collect(),
            from,
        }
    }))
}

/// The links of `member`: a dependency on a member of its workspace by its
/// name, by `workspace:`, or a dependency on the folder of a project by
/// `file:`, `link:`, or `portal:`.
fn links(member: &Member, members: &[Member], unreadable: &[Unreadable]) -> Vec<FoundLink> {
    let from = folder::join(&member.folder, MANIFEST);
    let by_name = |name: &str| {
        members.iter().find(|other| {
            other.package.name.as_deref() == Some(name)
                && other.workspace == member.workspace
                && member.workspace != member.folder
        })
    };
    let by_folder = |base: &str, path: &str| {
        folder::resolve(base, path)
            .and_then(|target| members.iter().find(|other| other.folder == target))
    };
    let mut links: Vec<FoundLink> = Vec::new();
    for (name, wanted) in member.package.every_dependency() {
        let path = FOLDER_PROTOCOLS
            .iter()
            .find_map(|protocol| wanted.strip_prefix(protocol));
        let target = match (path, wanted.strip_prefix("workspace:")) {
            (Some(path), _) => {
                let target = folder::resolve(&member.folder, path);
                if let Some(each) = unreadable
                    .iter()
                    .find(|each| Some(&each.folder) == target.as_ref())
                {
                    push(&mut links, &each.folder, &from);
                }
                by_folder(&member.folder, path)
            }
            (None, Some(range))
                if range.starts_with('.') || range.contains('/') && !range.starts_with('@') =>
            {
                by_folder(&member.workspace, range)
            }
            (None, Some(range)) => match range.rfind('@').filter(|at| *at > 0) {
                Some(at) => by_name(&range[..at]),
                None => by_name(name),
            },
            (None, None) => by_name(name),
        };
        match target {
            Some(target) if target.folder != member.folder => {
                push(&mut links, &target.folder, &from);
            }
            Some(_) => {}
            None if member.workspace != member.folder && path.is_none() => {
                // A name that no member that can be read has: link to each
                // member of the workspace whose manifest cannot be read and
                // that it can name, by `workspace:` or by the name of its
                // folder.
                let unscoped = name.rsplit('/').next().unwrap_or(name);
                let workspace_protocol = wanted.starts_with("workspace:");
                for each in unreadable.iter().filter(|each| {
                    each.workspace == member.workspace
                        && (workspace_protocol || each.folder.rsplit('/').next() == Some(unscoped))
                }) {
                    push(&mut links, &each.folder, &from);
                }
            }
            None => {}
        }
    }
    links.sort_by(|left, right| left.path.cmp(&right.path));
    links
}

/// Adds a link to `path` from `from` to `links`, unless it is there.
fn push(links: &mut Vec<FoundLink>, path: &str, from: &str) {
    if !links.iter().any(|link| link.path == path) {
        links.push(FoundLink {
            path: path.to_owned(),
            from: from.to_owned(),
            only_tests: false,
        });
    }
}

/// The workspace in `path`, with its lockfile when it can read its form. A
/// project that is its own workspace has the root files of its own folder.
fn workspace(
    sys: &dyn Sys,
    root: &Path,
    path: &str,
    package: Option<&Package>,
    has_members: bool,
    read: &mut Vec<String>,
) -> (Workspace, Option<Lockfile>) {
    let there = |name: &str| manager::exists(sys, root, &folder::join(path, name));
    let manager = Manager::of(sys, root, path, package);
    let lockfile = manager.lockfiles().iter().copied().find(|name| there(name));
    let berry = (manager == Manager::YarnBerry).then(|| Berry::read(sys, root, path));
    let mut files: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if there(name) && !files.iter().any(|file| file == name) {
            files.push(name.to_owned());
        }
    };
    add(MANIFEST);
    lockfile.into_iter().for_each(&mut add);
    manager::LOCKFILES.into_iter().for_each(&mut add);
    add(PNPM_WORKSPACE);
    manager.root_files().iter().copied().for_each(&mut add);
    if let Some(program) = berry.as_ref().and_then(|berry| berry.yarn_path.as_deref()) {
        add(program);
    }
    let lockfiles = manager::LOCKFILES
        .into_iter()
        .chain([PNPM_WORKSPACE, YARNRC]);
    for name in lockfiles {
        if files.iter().any(|file| file == name) {
            read.push(folder::join(path, name));
        }
    }
    let parsed = lockfile.and_then(|name| {
        let lockfile = folder::join(path, name);
        let text = sys.read(&root.join(&lockfile)).ok()?;
        Lockfile::parse(name, &String::from_utf8_lossy(&text))
    });
    let made = berry.map_or(NODE_MODULES, |berry| berry.made);
    let workspace = Workspace {
        path: path.to_owned(),
        files,
        lockfile: lockfile.map(str::to_owned),
        stub: if has_members {
            vec![MANIFEST.to_owned()]
        } else {
            Vec::new()
        },
        empty: Vec::new(),
        keep: manager
            .keep()
            .iter()
            .map(|keep| (*keep).to_owned())
            .collect(),
        install: Some(manager.install(lockfile.is_some()).to_owned()),
        made: vec![made.to_owned()],
    };
    (workspace, parsed)
}

/// The text of the file `path` from `root`, or `None` when there is none.
fn text(sys: &dyn Sys, root: &Path, path: &str) -> Result<Option<String>, ExtensionError> {
    match sys.read(&root.join(path)) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
        Err(error) => Err(ExtensionError::new(format!(
            "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_api::{Language, TasksAnswer, TasksQuestion};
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
                shown("test", "npm run test", "^test", "",),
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

    /// The answer of `find`, and the tasks of each project, for `files`
    /// below `/work/acme`.
    fn found(files: &[(&str, &str)], folders: &[&str]) -> (FindAnswer, Vec<TasksAnswer>) {
        let mut world = World::new(1);
        for (path, text) in files {
            world.files_mut().write(format!("/work/acme/{path}"), *text);
        }
        let question = question(folders);
        world
            .run(async |sys| {
                let answer = find(sys, &question).unwrap();
                let mut tasks = Vec::new();
                for project in &answer.projects {
                    let asked = TasksQuestion {
                        root: question.root.clone(),
                        project: project.clone(),
                    };
                    tasks.push(Npm.tasks(sys, &asked).await.unwrap());
                }
                (answer, tasks)
            })
            .finished()
            .unwrap()
    }

    const FOLDERS: [&str; 7] = [
        ".",
        "apps",
        "apps/web",
        "apps/old",
        "libs",
        "libs/ui",
        "libs/other",
    ];

    const MEMBERS: [(&str, &str); 4] = [
        (
            "apps/web/package.json",
            r#"{"name": "@acme/web", "scripts": {"test": "vitest run"}, "dependencies": {"@acme/ui": "workspace:*", "pad": "workspace:@acme/other@*", "old": "link:../old"}}"#,
        ),
        ("apps/old/package.json", r#"{"name": "@acme/old"}"#),
        ("libs/ui/package.json", r#"{"name": "@acme/ui"}"#),
        ("libs/other/package.json", r#"{"name": "@acme/other"}"#),
    ];

    fn paths(answer: &FindAnswer) -> Vec<&str> {
        answer
            .projects
            .iter()
            .map(|project| project.path.as_str())
            .collect()
    }

    fn needs(project: &FoundProject) -> Vec<&str> {
        project
            .needs
            .iter()
            .map(|link| link.path.as_str())
            .collect()
    }

    #[test]
    fn a_pnpm_workspace_lists_its_members_in_its_yaml_and_links_by_workspace() {
        let lock = "lockfileVersion: '9.0'\n\nimporters:\n\n  .: {}\n\n  apps/web:\n    dependencies:\n      '@acme/ui':\n        specifier: workspace:*\n        version: link:../../libs/ui\n\n  libs/ui: {}\n\n  libs/other: {}\n";
        let mut files = vec![
            ("package.json", r#"{"private": true}"#),
            (
                "pnpm-workspace.yaml",
                "packages:\n  - 'apps/*'\n  - 'libs/*'\n  - '!apps/old'\n",
            ),
            ("pnpm-lock.yaml", lock),
        ];
        files.extend(MEMBERS);
        let (answer, tasks) = found(&files, &FOLDERS);
        assert_eq!(
            paths(&answer),
            ["apps/old", "apps/web", "libs/other", "libs/ui"]
        );
        let web = &answer.projects[1];
        assert_eq!(web.workspace, ".");
        assert_eq!(needs(web), ["apps/old", "libs/other", "libs/ui"]);
        assert!(web.locked.is_some());
        assert_eq!(answer.projects[0].workspace, "apps/old");
        assert_eq!(answer.projects[0].locked, None);
        let workspace = answer
            .workspaces
            .iter()
            .find(|workspace| workspace.path == ".")
            .unwrap();
        assert_eq!(
            workspace.files,
            ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"]
        );
        assert_eq!(workspace.lockfile.as_deref(), Some("pnpm-lock.yaml"));
        assert_eq!(
            workspace.install.as_deref(),
            Some("pnpm install --frozen-lockfile")
        );
        assert_eq!(workspace.made, ["node_modules"]);
        assert_eq!(workspace.keep, ["~/.local/share/pnpm", "~/.cache/pnpm"]);
        assert!(answer.read.contains(&"pnpm-workspace.yaml".to_owned()));
        assert!(answer.read.contains(&"pnpm-lock.yaml".to_owned()));
        let test = &tasks[1].tasks[0];
        assert_eq!(test.run, ["pnpm run test"]);
        assert_eq!(test.tools, ["node", "pnpm"]);
    }

    #[test]
    fn a_yarn_berry_workspace_names_its_yarn_path_and_what_its_linker_makes() {
        let lock = "__metadata:\n  version: 8\n  cacheKey: 10c0\n\n\"@acme/web@workspace:apps/web\":\n  resolution: \"@acme/web@workspace:apps/web\"\n\n\"acme@workspace:.\":\n  resolution: \"acme@workspace:.\"\n";
        let files = [
            (
                "package.json",
                r#"{"private": true, "workspaces": ["apps/*", "libs/*"]}"#,
            ),
            (
                ".yarnrc.yml",
                "nodeLinker: node-modules\nyarnPath: .yarn/releases/yarn-4.5.0.cjs\n",
            ),
            (".yarn/releases/yarn-4.5.0.cjs", ""),
            ("yarn.lock", lock),
            (
                "apps/web/package.json",
                r#"{"name": "@acme/web", "scripts": {"build": "vite build"}, "dependencies": {"@acme/ui": "workspace:libs/ui"}}"#,
            ),
            ("libs/ui/package.json", r#"{"name": "@acme/ui"}"#),
        ];
        let (answer, tasks) = found(&files, &FOLDERS);
        assert_eq!(needs(&answer.projects[0]), ["libs/ui"]);
        assert!(answer.projects[0].locked.is_some());
        assert_eq!(answer.projects[1].locked, None);
        let workspace = &answer.workspaces[0];
        assert_eq!(
            workspace.files,
            [
                "package.json",
                "yarn.lock",
                ".yarnrc.yml",
                ".yarn/releases/yarn-4.5.0.cjs"
            ]
        );
        assert_eq!(
            workspace.install.as_deref(),
            Some("yarn install --immutable")
        );
        assert_eq!(workspace.made, ["node_modules"]);
        assert_eq!(workspace.keep, ["~/.yarn/berry/cache"]);
        assert_eq!(tasks[0].tasks[0].run, ["yarn run build"]);
        assert_eq!(tasks[0].tasks[0].tools, ["node", "yarn"]);
    }

    #[test]
    fn a_yarn_berry_workspace_with_plug_and_play_makes_its_loader() {
        let files = [
            (
                "package.json",
                r#"{"workspaces": ["libs/*"], "packageManager": "yarn@4.5.0"}"#,
            ),
            ("libs/ui/package.json", r#"{"name": "@acme/ui"}"#),
        ];
        let (answer, _) = found(&files, &FOLDERS);
        assert_eq!(answer.workspaces[0].made, [".pnp.cjs"]);
        assert_eq!(
            answer.workspaces[0].install.as_deref(),
            Some("yarn install")
        );
    }

    #[test]
    fn a_yarn_classic_workspace_cannot_tell_the_locked_packages_of_a_member() {
        let files = [
            (
                "package.json",
                r#"{"private": true, "workspaces": ["libs/*"]}"#,
            ),
            (
                "yarn.lock",
                "# yarn lockfile v1\n\n\nms@^2.1.1:\n  version \"2.1.3\"\n",
            ),
            (
                "libs/ui/package.json",
                r#"{"name": "@acme/ui", "scripts": {"test": "jest"}, "dependencies": {"ms": "^2.1.1"}}"#,
            ),
        ];
        let (answer, tasks) = found(&files, &FOLDERS);
        assert_eq!(answer.projects[0].locked, None);
        let workspace = &answer.workspaces[0];
        assert_eq!(workspace.lockfile.as_deref(), Some("yarn.lock"));
        assert_eq!(
            workspace.install.as_deref(),
            Some("yarn install --frozen-lockfile")
        );
        assert_eq!(workspace.keep, ["~/.cache/yarn"]);
        assert_eq!(tasks[0].tasks[0].run, ["yarn run test"]);
    }

    #[test]
    fn a_bun_workspace_locks_its_members_in_bun_lock() {
        let lock = r#"{"lockfileVersion": 1, "workspaces": {"": {"name": "acme"}, "libs/ui": {"name": "@acme/ui", "dependencies": {"clsx": "^2"}},}, "packages": {"clsx": ["clsx@2.1.0", "", {}, "sha512-clsx"],},}"#;
        let files = [
            (
                "package.json",
                r#"{"private": true, "workspaces": ["libs/*"]}"#,
            ),
            ("bun.lock", lock),
            ("bunfig.toml", ""),
            (
                "libs/ui/package.json",
                r#"{"name": "@acme/ui", "scripts": {"lint": "eslint ."}}"#,
            ),
        ];
        let (answer, tasks) = found(&files, &FOLDERS);
        assert!(answer.projects[0].locked.is_some());
        let workspace = &answer.workspaces[0];
        assert_eq!(workspace.files, ["package.json", "bun.lock", "bunfig.toml"]);
        assert_eq!(
            workspace.install.as_deref(),
            Some("bun install --frozen-lockfile")
        );
        assert_eq!(workspace.keep, ["~/.bun/install/cache"]);
        assert_eq!(tasks[0].tasks[0].run, ["bun run lint"]);
        assert_eq!(tasks[0].tasks[0].tools, ["node", "bun"]);
    }

    #[test]
    fn an_npm_lockfile_of_an_unknown_form_cannot_tell() {
        let lock = r#"{"lockfileVersion": 3, "packages": {"": {}, "libs/ui": {"dependencies": {"clsx": "^2"}}, "node_modules/clsx": {"version": "2.1.0", "integrity": "sha512-clsx"}}}"#;
        let mut files = vec![
            (
                "package.json",
                r#"{"private": true, "workspaces": ["libs/*"]}"#,
            ),
            ("package-lock.json", lock),
        ];
        files.extend(MEMBERS);
        let (answer, _) = found(&files, &FOLDERS);
        assert_eq!(
            paths(&answer),
            ["apps/old", "apps/web", "libs/other", "libs/ui"]
        );
        assert!(answer.projects[3].locked.is_some());
        assert_eq!(answer.projects[2].locked, None);
        files[1] = (
            "package-lock.json",
            r#"{"lockfileVersion": 1, "dependencies": {}}"#,
        );
        let (answer, _) = found(&files, &FOLDERS);
        assert_eq!(answer.projects[3].locked, None);
    }

    #[test]
    fn a_project_is_named_by_its_folder_and_not_by_its_manifest() {
        let files = [("libs/ui/package.json", r#"{"name": "@acme/design-system"}"#)];
        let (answer, _) = found(&files, &FOLDERS);
        assert_eq!(paths(&answer), ["libs/ui"]);
    }

    #[test]
    fn every_lockfile_at_the_root_is_a_root_file_and_only_the_one_of_the_manager_is_locked() {
        let lock = r#"{"lockfileVersion": 3, "packages": {"": {}, "libs/ui": {}}}"#;
        let files = [
            (
                "package.json",
                r#"{"workspaces": ["libs/*"], "packageManager": "npm@11.0.0"}"#,
            ),
            ("package-lock.json", lock),
            ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
            ("yarn.lock", "# yarn lockfile v1\n"),
            ("bun.lock", "{}"),
            ("tsconfig.base.json", "{}"),
            ("libs/ui/package.json", r#"{"name": "@acme/ui"}"#),
        ];
        let (answer, _) = found(&files, &FOLDERS);
        let workspace = &answer.workspaces[0];
        assert_eq!(
            workspace.files,
            [
                "package.json",
                "package-lock.json",
                "pnpm-lock.yaml",
                "yarn.lock",
                "bun.lock"
            ]
        );
        assert_eq!(workspace.lockfile.as_deref(), Some("package-lock.json"));
        assert_eq!(workspace.install.as_deref(), Some("npm ci"));
        assert!(answer.projects[0].locked.is_some());
        for lockfile in [
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "bun.lock",
        ] {
            assert!(answer.read.contains(&lockfile.to_owned()), "{lockfile}");
        }
    }

    #[test]
    fn a_project_with_the_lockfile_of_another_manager_installs_with_that_manager() {
        for (lockfile, install) in [
            ("pnpm-lock.yaml", "pnpm install --frozen-lockfile"),
            ("yarn.lock", "yarn install --frozen-lockfile"),
            ("bun.lockb", "bun install --frozen-lockfile"),
        ] {
            let path = format!("libs/ui/{lockfile}");
            let files = [
                ("libs/ui/package.json", r#"{"name": "ui"}"#),
                (path.as_str(), ""),
            ];
            let (answer, _) = found(&files, &FOLDERS);
            let workspace = &answer.workspaces[0];
            assert_eq!(workspace.install.as_deref(), Some(install), "{lockfile}");
            assert_eq!(workspace.lockfile.as_deref(), Some(lockfile));
            assert_eq!(answer.projects[0].locked, None, "{lockfile}");
        }
    }

    #[test]
    fn a_script_with_a_colon_is_a_task_and_one_with_another_unsafe_name_is_not() {
        let files = [(
            "libs/ui/package.json",
            r#"{"scripts": {"test": "vitest", "test:unit": "vitest", "../../x": "rm", "my script": "x"}}"#,
        )];
        let (_, tasks) = found(&files, &FOLDERS);
        let names: Vec<(&str, &str)> = tasks[0]
            .tasks
            .iter()
            .map(|task| (task.name.as_str(), task.run[0].as_str()))
            .collect();
        assert_eq!(
            names,
            [("test", "npm run test"), ("test.unit", "npm run test:unit")]
        );
    }

    /// A manifest that cannot be read fails its own project, with the fix.
    #[test]
    fn a_manifest_that_cannot_be_read_fails_only_its_project() {
        let mut world = World::new(1);
        world
            .files_mut()
            .create_folder("/work/acme/libs/ui/package.json");
        let answer = world
            .run(async |sys| find(sys, &question(&FOLDERS)))
            .finished()
            .unwrap()
            .unwrap();
        let failure = answer.projects[0].failure.as_ref().unwrap();
        assert!(
            failure
                .error
                .starts_with("cannot read libs/ui/package.json: "),
            "{failure}"
        );
        assert_eq!(
            failure.fix,
            "give urepo the right to read libs/ui/package.json"
        );
    }

    /// In a workspace, a member that names a member whose manifest cannot
    /// be read, by `workspace:` or by the name of its folder, links to it.
    /// The other members are found as always.
    #[test]
    fn a_member_links_to_a_member_whose_manifest_cannot_be_read() {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write(
            "/work/acme/package.json",
            r#"{"workspaces": ["packages/*"]}"#,
        );
        files.write("/work/acme/packages/broken/package.json", "{");
        files.write(
            "/work/acme/packages/app/package.json",
            r#"{"name": "app", "dependencies": {"@acme/broken": "*", "react": "19"}}"#,
        );
        files.write(
            "/work/acme/packages/other/package.json",
            r#"{"name": "other", "dependencies": {"anything": "workspace:*"}}"#,
        );
        files.write(
            "/work/acme/packages/alone/package.json",
            r#"{"name": "alone", "dependencies": {"react": "19"}}"#,
        );
        let folders = [
            ".",
            "packages",
            "packages/alone",
            "packages/app",
            "packages/broken",
            "packages/other",
        ];
        let answer = world
            .run(async |sys| find(sys, &question(&folders)))
            .finished()
            .unwrap()
            .unwrap();
        let found: Vec<(&str, Vec<&str>, bool)> = answer
            .projects
            .iter()
            .map(|project| {
                let needs = project
                    .needs
                    .iter()
                    .map(|link| link.path.as_str())
                    .collect();
                (project.path.as_str(), needs, project.failure.is_some())
            })
            .collect();
        assert_eq!(
            found,
            [
                ("packages/alone", vec![], false),
                ("packages/app", vec!["packages/broken"], false),
                ("packages/other", vec!["packages/broken"], false),
                ("packages/broken", vec![], true),
            ]
        );
    }
}
