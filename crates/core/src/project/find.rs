//! Finds the projects of a repository.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use urepo_api::path::inside;
use urepo_api::{
    Config, ExtensionError, FILE, FindQuestion, FoundProject, FoundTask, Language, Link, Project,
    TasksQuestion, Workspace, is_project_name,
};
use urepo_sys::Sys;

use crate::project::error::ProjectError;
use crate::project::folders;
use crate::project::rings;
use crate::project::tasks;
use crate::words;

/// A project that one language found, with its workspace.
struct Found<'language> {
    project: FoundProject,
    workspace: Workspace,
    language: &'language dyn Language,
}

/// The projects of the repository at `root`, by name.
///
/// Each language extension answers `find` one time for the whole repository,
/// in the folders that hold one of `files`, and `tasks` for each of its
/// projects. A project has the name of its folder. When two folders have
/// one name, each project takes the shortest end of its path that no other
/// project shares. The file then adds and removes links, and changes tasks.
/// What the file writes wins over what an extension finds.
///
/// # Errors
///
/// When an extension cannot answer, when a folder is a project of two
/// languages and the file does not choose, when the file names a project
/// that no folder holds, and when `[check]` names a task that no project
/// has.
pub async fn find(
    sys: &dyn Sys,
    root: &Path,
    config: &Config,
    languages: &[Box<dyn Language>],
    files: &[String],
) -> Result<Vec<Project>, ProjectError> {
    let question = FindQuestion {
        root: root.to_path_buf(),
        folders: folders::folders(files, &config.ignore),
    };
    let mut found: BTreeMap<String, Vec<Found<'_>>> = BTreeMap::new();
    for language in languages {
        let failed = |source: ExtensionError| ProjectError::Language {
            lang: language.name().to_owned(),
            source,
        };
        let answer = language.find(sys, &question).await.map_err(failed)?;
        for project in answer.projects {
            if config
                .ignore
                .iter()
                .any(|ignored| inside(&project.path, ignored))
            {
                continue;
            }
            let workspace = answer
                .workspaces
                .iter()
                .find(|workspace| workspace.path == project.workspace)
                .cloned()
                .ok_or_else(|| {
                    failed(ExtensionError::new(format!(
                        "{} is in the workspace {}, and the answer has no such workspace\n  fix: report it to the makers of the extension of this language",
                        project.path, project.workspace
                    )))
                })?;
            found.entry(project.path.clone()).or_default().push(Found {
                project,
                workspace,
                language: language.as_ref(),
            });
        }
    }
    let names = names(&config.name, found.keys().map(String::as_str));
    check_typed(&names)?;
    check_names(config, &names)?;
    let mut projects = Vec::with_capacity(found.len());
    for (path, candidates) in found {
        let name = &names[&path];
        let chosen = choose(config, name, candidates)?;
        let lang = chosen.language.name();
        let found_tasks = if chosen.project.failure.is_some() {
            failed_tasks(config, lang)
        } else {
            chosen
                .language
                .tasks(
                    sys,
                    &TasksQuestion {
                        root: root.to_path_buf(),
                        project: chosen.project.clone(),
                    },
                )
                .await
                .map_err(|source| ProjectError::Language {
                    lang: lang.to_owned(),
                    source,
                })?
                .tasks
        };
        let tasks = tasks::tasks(config, name, lang, found_tasks)?;
        if path == "." && tasks.is_empty() {
            continue;
        }
        let written = config.projects.get(name);
        projects.push(Project {
            name: name.clone(),
            path,
            lang: lang.to_owned(),
            needs: needs(config, name, &chosen.project, &names)?,
            deploy: written.and_then(|written| written.deploy.clone()),
            tasks,
            services: written.and_then(|written| written.services.clone()),
            tools: written
                .map(|written| written.tools.clone())
                .unwrap_or_default(),
            workspace: chosen.workspace,
            locked: chosen.project.locked,
            failure: chosen.project.failure,
        });
    }
    check_root(config, &projects)?;
    tasks::outputs(&mut projects)?;
    projects.sort_by(|left, right| left.name.cmp(&right.name));
    rings::check(config, &projects)?;
    check_tasks(config, &projects)?;
    Ok(projects)
}

/// The tasks of a project whose manifest cannot be read: the check tasks,
/// with no command, so that urepo can fail each one.
fn failed_tasks(config: &Config, lang: &str) -> Vec<FoundTask> {
    config
        .check
        .iter()
        .map(|name| FoundTask {
            name: name.clone(),
            run: Vec::new(),
            after: Vec::new(),
            outputs: Vec::new(),
            from: lang.to_owned(),
            tools: Vec::new(),
            together: None,
        })
        .collect()
}

/// The names of `names` nearest in spelling to `name`, within two edits,
/// for a fix that names the project that a person meant.
#[must_use]
pub fn close_names<'names>(name: &str, names: &[&'names str]) -> Vec<&'names str> {
    words::nearest_close(name, names)
}

/// The name of the project in each folder of `paths`: the last name of its
/// folder, or more of its path when another folder ends the same way. The
/// project at the root takes `repository`, the name of the repository.
fn names<'path>(
    repository: &str,
    paths: impl Iterator<Item = &'path str>,
) -> BTreeMap<String, String> {
    let paths: Vec<Vec<&str>> = paths
        .map(|path| path.split('/').collect::<Vec<&str>>())
        .collect();
    let ending = |parts: &[&'path str], length: usize| -> Option<String> {
        (length <= parts.len()).then(|| parts[parts.len() - length..].join("/"))
    };
    let mut endings: BTreeMap<String, usize> = BTreeMap::new();
    let longest = paths.iter().map(Vec::len).max().unwrap_or(0);
    for length in 1..=longest {
        for parts in &paths {
            if let Some(ending) = ending(parts, length) {
                *endings.entry(ending).or_default() += 1;
            }
        }
    }
    let mut names = BTreeMap::new();
    for parts in &paths {
        let path = parts.join("/");
        let name = if path == "." {
            if repository.is_empty() {
                ".".to_owned()
            } else {
                repository.to_owned()
            }
        } else {
            (1..=parts.len())
                .filter_map(|length| ending(parts, length))
                .find(|ending| endings[ending] == 1)
                .unwrap_or_else(|| path.clone())
        };
        names.insert(path, name);
    }
    names
}

/// Checks that the name of each folder project can be typed back.
fn check_typed(names: &BTreeMap<String, String>) -> Result<(), ProjectError> {
    match names
        .iter()
        .find(|(path, name)| *path != "." && !is_project_name(name))
    {
        Some((path, name)) => Err(ProjectError::File {
            line: None,
            message: format!(
                "the folder {path} holds a project named {name}, which cannot be typed back: a name holds letters, digits, ., _, and -, and is not all"
            ),
            fix: format!("rename the folder {path}, or add \"{path}\" to ignore in urepo.toml"),
        }),
        None => Ok(()),
    }
}

/// Checks that no folder project has the name of the repository when the
/// root of the repository is a project, which takes that name.
fn check_root(config: &Config, projects: &[Project]) -> Result<(), ProjectError> {
    if !projects.iter().any(|project| project.path == ".") {
        return Ok(());
    }
    match projects
        .iter()
        .find(|project| project.path != "." && project.name == config.name)
    {
        Some(folder) => Err(ProjectError::RootName {
            name: config.name.clone(),
            path: folder.path.clone(),
        }),
        None => Ok(()),
    }
}

/// The one project of `candidates`, which languages found in one folder.
fn choose<'language>(
    config: &Config,
    name: &str,
    mut candidates: Vec<Found<'language>>,
) -> Result<Found<'language>, ProjectError> {
    if candidates.len() == 1 {
        return Ok(candidates.remove(0));
    }
    let chosen = config
        .projects
        .get(name)
        .and_then(|written| written.lang.as_deref());
    if let Some(position) = candidates
        .iter()
        .position(|candidate| Some(candidate.language.name()) == chosen)
    {
        return Ok(candidates.remove(position));
    }
    Err(ProjectError::TwoLanguages {
        name: name.to_owned(),
        path: candidates[0].project.path.clone(),
        first: candidates[0].language.name().to_owned(),
        second: candidates[1].language.name().to_owned(),
    })
}

/// Checks that each project that the file names exists: each
/// `[project.<name>]`, and each name of `needs` and `without`.
fn check_names(config: &Config, names: &BTreeMap<String, String>) -> Result<(), ProjectError> {
    let mut known: Vec<&str> = names.values().map(String::as_str).collect();
    known.sort_unstable();
    for (name, written) in &config.projects {
        if !known.contains(&name.as_str()) {
            let table = format!("project.{name}");
            let close: Vec<String> = words::nearest_close(name, &known)
                .iter()
                .map(|close| format!("[project.{close}]"))
                .collect();
            let fix = match close.as_slice() {
                [] => format!("remove [{table}]"),
                [one] => format!("write {one}, or remove [{table}]"),
                many => format!("write one of {}, or remove [{table}]", many.join(", ")),
            };
            return Err(ProjectError::File {
                line: config.line(&table),
                message: format!("{table} matches no project"),
                fix,
            });
        }
        if written.needs.contains(name) {
            let key = format!("project.{name}.needs");
            return Err(ProjectError::File {
                line: config.line(&key),
                message: format!("{key} names {name}, the project itself"),
                fix: format!("remove \"{name}\" from {key}"),
            });
        }
        if let Some(both) = written
            .without
            .iter()
            .find(|unwanted| written.needs.contains(unwanted))
        {
            let key = format!("project.{name}.without");
            return Err(ProjectError::File {
                line: config.line(&key),
                message: format!("{key} names {both}, which project.{name}.needs adds"),
                fix: format!(
                    "remove \"{both}\" from project.{name}.needs, or from project.{name}.without"
                ),
            });
        }
        for (key, listed) in [("needs", &written.needs), ("without", &written.without)] {
            let key = format!("project.{name}.{key}");
            if let Some(missing) = listed
                .iter()
                .find(|needed| !known.contains(&needed.as_str()))
            {
                let remove = format!("remove \"{missing}\" from {key}");
                let fix = match words::nearest_close(missing, &known).as_slice() {
                    [] => remove,
                    [one] => format!("{remove}, or write {one}"),
                    many => format!("{remove}, or write one of {}", many.join(", ")),
                };
                return Err(ProjectError::File {
                    line: config.line(&key),
                    message: format!("{key} names {missing}, which is not a project"),
                    fix,
                });
            }
        }
    }
    Ok(())
}

/// Checks that each task of `[check]` is a task of a project, and that each
/// `after` of the file names a task that exists.
fn check_tasks(config: &Config, projects: &[Project]) -> Result<(), ProjectError> {
    if projects.is_empty() {
        return Ok(());
    }
    let known: BTreeSet<&str> = projects
        .iter()
        .flat_map(|project| project.tasks.iter().map(|task| task.name.as_str()))
        .collect();
    if let Some(task) = config
        .check
        .iter()
        .find(|task| !known.contains(task.as_str()))
    {
        return Err(ProjectError::File {
            line: config.line("check.tasks"),
            message: format!("check.tasks names {task}, and no project has a task {task}"),
            fix: format!("remove \"{task}\" from check.tasks"),
        });
    }
    for project in projects {
        let layers = [
            (
                format!("lang.{}.task", project.lang),
                config.languages.get(&project.lang).map(|lang| &lang.tasks),
            ),
            (
                format!("project.{}.task", project.name),
                config.projects.get(&project.name).map(|own| &own.tasks),
            ),
        ];
        for (table, tasks) in layers {
            for (task, written) in tasks.into_iter().flatten() {
                let key = format!("{table}.{task}.after");
                for after in written.after.iter().flatten() {
                    if let Some(missing) = missing(projects, &known, project, after) {
                        return Err(ProjectError::File {
                            line: config.line(&key),
                            message: format!("{key} names {after}, and {missing}"),
                            fix: format!("remove \"{after}\" from {key}"),
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

/// What is missing for `after` of a task of `project`, such as `q is not a
/// project`, or `None` when the task that it names exists.
fn missing(
    projects: &[Project],
    known: &BTreeSet<&str>,
    project: &Project,
    after: &str,
) -> Option<String> {
    if let Some(task) = after.strip_prefix('^') {
        return (!known.contains(task)).then(|| format!("no project has a task {task}"));
    }
    let (owner, task) = match after.split_once(':') {
        Some((owner, task)) => match projects.iter().find(|found| found.name == owner) {
            Some(found) => (found, task),
            None => return Some(format!("{owner} is not a project")),
        },
        None => (project, after),
    };
    owner
        .task(task)
        .is_none()
        .then(|| format!("{} has no task {task}", owner.name))
}

/// The links of the project `name`: those of its manifest, less `without`,
/// and those of `needs`. A link of a manifest to a folder that holds no
/// project, or that `ignore` hides, stays as a link to that folder, written
/// with a last `/`, such as `vendor/d/`, so its files are not forgotten.
///
/// # Errors
///
/// When `without` names a project that no manifest link of `name` reaches.
fn needs(
    config: &Config,
    name: &str,
    project: &FoundProject,
    names: &BTreeMap<String, String>,
) -> Result<Vec<Link>, ProjectError> {
    let written = config.projects.get(name);
    let without = written
        .map(|written| written.without.as_slice())
        .unwrap_or_default();
    let mut found: Vec<Link> = Vec::new();
    for link in &project.needs {
        let needed = names
            .get(&link.path)
            .cloned()
            .unwrap_or_else(|| format!("{}/", link.path));
        if needed != name && !found.iter().any(|known| known.project == needed) {
            found.push(Link {
                project: needed,
                from: link.from.clone(),
            });
        }
    }
    if let Some(unwanted) = without
        .iter()
        .find(|unwanted| !found.iter().any(|link| &link.project == *unwanted))
    {
        let key = format!("project.{name}.without");
        return Err(ProjectError::File {
            line: config.line(&key),
            message: format!("{key} names {unwanted}, which {name} does not need"),
            fix: format!("remove \"{unwanted}\" from {key}"),
        });
    }
    let mut links: Vec<Link> = found
        .into_iter()
        .filter(|link| !without.contains(&link.project))
        .collect();
    for needed in written
        .map(|written| written.needs.as_slice())
        .unwrap_or_default()
    {
        if !links.iter().any(|link| &link.project == needed) {
            links.push(Link {
                project: needed.clone(),
                from: FILE.to_owned(),
            });
        }
    }
    links.sort_by(|left, right| left.project.cmp(&right.project));
    Ok(links)
}

#[cfg(test)]
mod tests {
    use urepo_api::{FindAnswer, FoundLink, ManifestFailure, ProjectConfig, TasksAnswer};
    use urepo_sys::BoxFuture;
    use urepo_sys::sim::World;

    use super::*;

    /// A language that finds `web` in two folders, and `lib`, which both
    /// `web` need by their folder.
    struct Web;

    impl Language for Web {
        fn name(&self) -> &str {
            "js"
        }

        fn find<'a>(
            &'a self,
            _: &'a dyn Sys,
            _: &'a FindQuestion,
        ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
            Box::pin(async {
                let project = |path: &str, needs: &[&str]| FoundProject {
                    path: path.to_owned(),
                    workspace: path.to_owned(),
                    needs: needs
                        .iter()
                        .map(|needed| FoundLink {
                            path: (*needed).to_owned(),
                            from: format!("{path}/package.json"),
                        })
                        .collect(),
                    locked: None,
                    failure: None,
                };
                let paths = ["service/web", "console/web", "libs/lib"];
                Ok(FindAnswer {
                    workspaces: paths
                        .iter()
                        .map(|path| Workspace {
                            path: (*path).to_owned(),
                            ..Workspace::default()
                        })
                        .collect(),
                    projects: vec![
                        project("service/web", &["libs/lib"]),
                        project("console/web", &["libs/lib", "gone"]),
                        project("libs/lib", &[]),
                    ],
                    read: Vec::new(),
                })
            })
        }

        fn tasks<'a>(
            &'a self,
            _: &'a dyn Sys,
            _: &'a TasksQuestion,
        ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
            Box::pin(async {
                Ok(TasksAnswer {
                    tasks: vec![FoundTask {
                        name: "test".to_owned(),
                        run: vec!["npm run test".to_owned()],
                        after: vec!["^test".to_owned()],
                        outputs: Vec::new(),
                        from: "js".to_owned(),
                        tools: Vec::new(),
                        together: None,
                    }],
                })
            })
        }
    }

    fn found(config: &Config) -> Result<Vec<Project>, ProjectError> {
        let languages: Vec<Box<dyn Language>> = vec![Box::new(Web)];
        World::new(1)
            .run(async |sys| find(sys, Path::new("/repo"), config, &languages, &[]).await)
            .finished()
            .unwrap()
    }

    #[test]
    fn projects_are_named_by_their_folders_and_linked_by_them() {
        let projects = found(&Config::default()).unwrap();
        let shown: Vec<(String, Vec<String>)> = projects
            .iter()
            .map(|project| {
                let needs = project
                    .needs
                    .iter()
                    .map(|link| link.project.clone())
                    .collect();
                (project.name.clone(), needs)
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "console/web".to_owned(),
                    vec!["gone/".to_owned(), "lib".to_owned()]
                ),
                ("lib".to_owned(), vec![]),
                ("service/web".to_owned(), vec!["lib".to_owned()]),
            ]
        );
    }

    #[test]
    fn a_table_that_names_no_project_lists_the_close_names() {
        let mut config = Config::default();
        config
            .projects
            .insert("libs".to_owned(), ProjectConfig::default());
        assert_eq!(
            found(&config).unwrap_err().to_string(),
            "project.libs matches no project\n  fix: write [project.lib], or remove [project.libs]"
        );
    }

    #[test]
    fn a_check_task_that_no_project_has_is_refused() {
        let config = Config {
            check: vec!["test".to_owned(), "lint".to_owned()],
            ..Config::default()
        };
        assert_eq!(
            found(&config).unwrap_err().to_string(),
            "check.tasks names lint, and no project has a task lint\n  fix: remove \"lint\" from check.tasks"
        );
    }

    #[test]
    fn an_after_of_the_file_must_name_a_task_that_exists() {
        for (after, missing) in [
            ("q:build", "q is not a project"),
            ("lib:build", "lib has no task build"),
            ("zz", "lib has no task zz"),
            ("^nope", "no project has a task nope"),
        ] {
            let mut config = Config::default();
            let mut lib = ProjectConfig::default();
            lib.tasks.insert(
                "test".to_owned(),
                urepo_api::TaskConfig {
                    after: Some(vec![after.to_owned()]),
                    ..urepo_api::TaskConfig::default()
                },
            );
            config.projects.insert("lib".to_owned(), lib);
            assert_eq!(
                found(&config).unwrap_err().to_string(),
                format!(
                    "project.lib.task.test.after names {after}, and {missing}\n  fix: remove \"{after}\" from project.lib.task.test.after"
                )
            );
        }
    }

    #[test]
    fn a_project_cannot_need_itself_or_need_and_be_without_one_project() {
        let mut config = Config::default();
        let lib = ProjectConfig {
            needs: vec!["lib".to_owned()],
            ..ProjectConfig::default()
        };
        config.projects.insert("lib".to_owned(), lib);
        assert_eq!(
            found(&config).unwrap_err().to_string(),
            "project.lib.needs names lib, the project itself\n  fix: remove \"lib\" from project.lib.needs"
        );
        let mut config = Config::default();
        let web = ProjectConfig {
            needs: vec!["lib".to_owned()],
            without: vec!["lib".to_owned()],
            ..ProjectConfig::default()
        };
        config.projects.insert("service/web".to_owned(), web);
        assert_eq!(
            found(&config).unwrap_err().to_string(),
            "project.service/web.without names lib, which project.service/web.needs adds\n  fix: remove \"lib\" from project.service/web.needs, or from project.service/web.without"
        );
    }

    #[test]
    fn without_must_name_a_link_of_a_manifest() {
        let mut config = Config::default();
        let lib = ProjectConfig {
            without: vec!["service/web".to_owned()],
            ..ProjectConfig::default()
        };
        config.projects.insert("lib".to_owned(), lib);
        assert_eq!(
            found(&config).unwrap_err().to_string(),
            "project.lib.without names service/web, which lib does not need\n  fix: remove \"service/web\" from project.lib.without"
        );
    }

    #[test]
    fn a_folder_whose_name_cannot_be_typed_back_is_refused() {
        for folder in ["x:y", "p@q", "my app", "all"] {
            let names = BTreeMap::from([(folder.to_owned(), folder.to_owned())]);
            assert_eq!(
                check_typed(&names).unwrap_err().to_string(),
                format!(
                    "the folder {folder} holds a project named {folder}, which cannot be typed back: a name holds letters, digits, ., _, and -, and is not all\n  fix: rename the folder {folder}, or add \"{folder}\" to ignore in urepo.toml"
                )
            );
        }
    }

    /// A language that finds a project at the root, with tasks or not, and
    /// one in the folder `acme`.
    struct Rooted {
        root_tasks: bool,
    }

    impl Language for Rooted {
        fn name(&self) -> &str {
            "js"
        }

        fn find<'a>(
            &'a self,
            _: &'a dyn Sys,
            _: &'a FindQuestion,
        ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
            Box::pin(async {
                let project = |path: &str| FoundProject {
                    path: path.to_owned(),
                    workspace: ".".to_owned(),
                    needs: Vec::new(),
                    locked: None,
                    failure: None,
                };
                Ok(FindAnswer {
                    workspaces: vec![Workspace {
                        path: ".".to_owned(),
                        ..Workspace::default()
                    }],
                    projects: vec![project("."), project("acme")],
                    read: Vec::new(),
                })
            })
        }

        fn tasks<'a>(
            &'a self,
            _: &'a dyn Sys,
            question: &'a TasksQuestion,
        ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
            Box::pin(async move {
                if question.project.path == "." && !self.root_tasks {
                    return Ok(TasksAnswer::default());
                }
                Ok(TasksAnswer {
                    tasks: vec![FoundTask {
                        name: "test".to_owned(),
                        run: vec!["npm test".to_owned()],
                        after: Vec::new(),
                        outputs: Vec::new(),
                        from: "js".to_owned(),
                        tools: Vec::new(),
                        together: None,
                    }],
                })
            })
        }
    }

    fn rooted(root_tasks: bool) -> Result<Vec<Project>, ProjectError> {
        let languages: Vec<Box<dyn Language>> = vec![Box::new(Rooted { root_tasks })];
        let config = Config {
            name: "acme".to_owned(),
            ..Config::default()
        };
        World::new(1)
            .run(async |sys| find(sys, Path::new("/repo"), &config, &languages, &[]).await)
            .finished()
            .unwrap()
    }

    #[test]
    fn the_root_is_a_project_only_with_tasks_and_never_shares_a_name() {
        let projects = rooted(/* root_tasks */ false).unwrap();
        let paths: Vec<&str> = projects
            .iter()
            .map(|project| project.path.as_str())
            .collect();
        assert_eq!(paths, ["acme"]);
        assert_eq!(
            rooted(/* root_tasks */ true).unwrap_err().to_string(),
            "the root of the repository and the folder acme are both projects named acme\n  fix: change name in urepo.toml, or rename the folder acme"
        );
    }

    fn named(paths: &[&str]) -> Vec<String> {
        let names = names("acme", paths.iter().copied());
        paths.iter().map(|path| names[*path].clone()).collect()
    }

    #[test]
    fn a_project_has_the_name_of_its_folder() {
        assert_eq!(
            named(&["a", "apps/site.org", "."]),
            ["a", "site.org", "acme"]
        );
    }

    #[test]
    fn two_folders_with_one_name_take_the_shortest_end_that_is_unique() {
        assert_eq!(
            named(&["service/web", "console/web", "lib"]),
            ["service/web", "console/web", "lib"]
        );
        assert_eq!(
            named(&["web", "a/web", "x/a/web"]),
            ["web", "a/web", "x/a/web"]
        );
    }

    /// A language that finds one project, whose manifest cannot be read.
    struct Broken;

    impl Language for Broken {
        fn name(&self) -> &str {
            "js"
        }

        fn find<'a>(
            &'a self,
            _: &'a dyn Sys,
            _: &'a FindQuestion,
        ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
            Box::pin(async {
                Ok(FindAnswer {
                    workspaces: vec![Workspace {
                        path: "web".to_owned(),
                        ..Workspace::default()
                    }],
                    projects: vec![FoundProject {
                        path: "web".to_owned(),
                        workspace: "web".to_owned(),
                        needs: Vec::new(),
                        locked: None,
                        failure: Some(ManifestFailure {
                            error: "web/package.json cannot be read".to_owned(),
                            fix: "correct web/package.json".to_owned(),
                        }),
                    }],
                    read: Vec::new(),
                })
            })
        }

        fn tasks<'a>(
            &'a self,
            _: &'a dyn Sys,
            _: &'a TasksQuestion,
        ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
            Box::pin(async { Err(ExtensionError::new("never asked\n  fix: none")) })
        }
    }

    /// A project whose manifest cannot be read keeps its failure, and has
    /// the check tasks with no command, so that a run can fail each one.
    #[test]
    fn a_project_whose_manifest_cannot_be_read_keeps_its_failure_and_the_check_tasks() {
        let languages: Vec<Box<dyn Language>> = vec![Box::new(Broken)];
        let config = Config {
            name: "acme".to_owned(),
            check: vec!["build".to_owned(), "test".to_owned()],
            ..Config::default()
        };
        let projects = World::new(1)
            .run(async |sys| find(sys, Path::new("/repo"), &config, &languages, &[]).await)
            .finished()
            .unwrap()
            .unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(
            projects[0]
                .failure
                .as_ref()
                .map(|failure| failure.fix.as_str()),
            Some("correct web/package.json")
        );
        let tasks: Vec<(&str, usize)> = projects[0]
            .tasks
            .iter()
            .map(|task| (task.name.as_str(), task.run.len()))
            .collect();
        assert_eq!(tasks, [("build", 0), ("test", 0)]);
    }
}
