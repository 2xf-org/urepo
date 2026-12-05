//! Finds the projects of a repository.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use urepo_api::path::inside;
use urepo_api::{
    Config, ExtensionError, FILE, FindQuestion, FoundProject, Language, Link, Project,
    TasksQuestion, Workspace,
};
use urepo_sys::Sys;

use crate::project::error::ProjectError;
use crate::project::folders;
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
    check_names(config, &names)?;
    let mut projects = Vec::with_capacity(found.len());
    for (path, candidates) in found {
        let name = &names[&path];
        let chosen = choose(config, name, candidates)?;
        let answer = chosen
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
                lang: chosen.language.name().to_owned(),
                source,
            })?;
        let lang = chosen.language.name();
        let tasks = tasks::tasks(config, name, lang, answer.tasks).map_err(|error| match error {
            tasks::Error::Project(error) => error,
            tasks::Error::Output { task, output } => ProjectError::Language {
                lang: lang.to_owned(),
                source: ExtensionError::new(format!(
                    "it gives {name}:{task} the output {output:?}, which is not below the folder of {name}\n  fix: set outputs of {name}:{task} in [project.{name}.task.{task}] of urepo.toml"
                )),
            },
        })?;
        if path == "." && tasks.is_empty() {
            continue;
        }
        let written = config.projects.get(name);
        projects.push(Project {
            name: name.clone(),
            path,
            lang: lang.to_owned(),
            needs: needs(config, name, &chosen.project, &names),
            deploy: written.and_then(|written| written.deploy.clone()),
            tasks,
            services: written.and_then(|written| written.services.clone()),
            tools: written
                .map(|written| written.tools.clone())
                .unwrap_or_default(),
            workspace: chosen.workspace,
            locked: chosen.project.locked,
        });
    }
    check_root(config, &projects)?;
    projects.sort_by(|left, right| left.name.cmp(&right.name));
    check_tasks(config, &projects)?;
    Ok(projects)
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

/// Checks that each project that the file names exists.
fn check_names(config: &Config, names: &BTreeMap<String, String>) -> Result<(), ProjectError> {
    let known: Vec<&str> = names.values().map(String::as_str).collect();
    let unknown = |name: &str, key: String, fix: String| {
        let close = words::close(name, &known);
        ProjectError::Unknown {
            name: name.to_owned(),
            key,
            close: if close.is_empty() {
                String::new()
            } else {
                format!(". Close names: {}", close.join(", "))
            },
            fix,
        }
    };
    for (name, written) in &config.projects {
        if !known.contains(&name.as_str()) {
            return Err(unknown(
                name,
                format!("project.{name}"),
                format!("rename [project.{name}] to the name that urepo list shows, or remove it"),
            ));
        }
        for (key, listed) in [("needs", &written.needs), ("without", &written.without)] {
            if let Some(missing) = listed
                .iter()
                .find(|needed| !known.contains(&needed.as_str()))
            {
                return Err(unknown(
                    missing,
                    format!("project.{name}.{key}"),
                    format!("write a name that urepo list shows in project.{name}.{key}"),
                ));
            }
        }
    }
    Ok(())
}

/// Checks that each task of `[check]` is a task of a project.
fn check_tasks(config: &Config, projects: &[Project]) -> Result<(), ProjectError> {
    if projects.is_empty() {
        return Ok(());
    }
    let known: BTreeSet<&str> = projects
        .iter()
        .flat_map(|project| project.tasks.iter().map(|task| task.name.as_str()))
        .collect();
    match config
        .check
        .iter()
        .find(|task| !known.contains(task.as_str()))
    {
        Some(task) => Err(ProjectError::NoCheckTask { task: task.clone() }),
        None => Ok(()),
    }
}

/// The links of the project `name`: those of its manifest to a folder that
/// holds a project, less `without`, and those of `needs`.
fn needs(
    config: &Config,
    name: &str,
    project: &FoundProject,
    names: &BTreeMap<String, String>,
) -> Vec<Link> {
    let written = config.projects.get(name);
    let without = written
        .map(|written| written.without.as_slice())
        .unwrap_or_default();
    let mut links: Vec<Link> = Vec::new();
    for link in &project.needs {
        let Some(needed) = names.get(&link.path) else {
            continue;
        };
        if needed != name
            && !without.contains(needed)
            && !links.iter().any(|known| &known.project == needed)
        {
            links.push(Link {
                project: needed.clone(),
                from: link.from.clone(),
            });
        }
    }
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
    links
}

#[cfg(test)]
mod tests {
    use urepo_api::{FindAnswer, FoundLink, FoundTask, ProjectConfig, TasksAnswer};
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
                ("console/web".to_owned(), vec!["lib".to_owned()]),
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
            "urepo.toml names the project libs in project.libs, and no folder holds it. Close names: lib\n  fix: rename [project.libs] to the name that urepo list shows, or remove it"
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
            "[check] names the task lint, and no project has it\n  fix: remove \"lint\" from tasks in [check] of urepo.toml"
        );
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
}
