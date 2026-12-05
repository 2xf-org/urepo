//! Finds the projects of a repository.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_api::{Config, FindQuestion, FoundProject, Language, Link, Project, TasksQuestion};
use urepo_sys::Sys;

use crate::config::FILE;
use crate::path::inside;
use crate::project::error::ProjectError;
use crate::project::folders;
use crate::project::tasks;

/// The projects of the repository at `root`, by name.
///
/// Each language extension answers `find` one time for the whole repository,
/// in the folders that hold one of `files`, and `tasks` for each of its
/// projects. The file then adds and removes links, and changes tasks. What
/// the file writes wins over what an extension finds.
///
/// # Errors
///
/// When an extension cannot answer, when two projects have one name, when a
/// folder is a project of two languages and the file does not choose, and
/// when the file names a project that no folder holds.
pub async fn find(
    sys: &dyn Sys,
    root: &Path,
    config: &Config,
    languages: &[Box<dyn Language>],
    files: &[String],
) -> Result<Vec<Project>, ProjectError> {
    for (name, language) in &config.languages {
        if let Some(key) = language.unsupported.first() {
            return Err(ProjectError::Unsupported { what: key.clone() });
        }
        if !languages.iter().any(|known| known.name() == name) {
            return Err(ProjectError::Unsupported {
                what: format!("lang.{name}"),
            });
        }
    }
    let question = FindQuestion {
        root: root.to_path_buf(),
        folders: folders::folders(files, &config.ignore),
    };
    let mut found: BTreeMap<String, (FoundProject, &dyn Language)> = BTreeMap::new();
    for language in languages {
        let answer =
            language
                .find(sys, &question)
                .await
                .map_err(|error| ProjectError::Language {
                    lang: language.name().to_owned(),
                    message: error.message,
                })?;
        for project in answer.projects {
            add(config, &mut found, project, language.as_ref())?;
        }
    }
    check_names(config, &found)?;
    let mut projects = Vec::with_capacity(found.len());
    for (name, (project, language)) in &found {
        let answer = language
            .tasks(
                sys,
                &TasksQuestion {
                    root: root.to_path_buf(),
                    project: project.clone(),
                },
            )
            .await
            .map_err(|error| ProjectError::Language {
                lang: language.name().to_owned(),
                message: error.message,
            })?;
        let written = config.projects.get(name);
        let mut unsupported = written
            .map(|written| written.unsupported.clone())
            .unwrap_or_default();
        let own_file = if project.path == "." {
            FILE.to_owned()
        } else {
            format!("{}/{FILE}", project.path)
        };
        if project.path != "." && files.contains(&own_file) {
            unsupported.push(own_file);
        }
        projects.push(Project {
            name: name.clone(),
            path: project.path.clone(),
            lang: language.name().to_owned(),
            needs: needs(config, name, project, &found),
            deploy: written.and_then(|written| written.deploy.clone()),
            tasks: tasks::tasks(config, name, language.name(), answer.tasks)?,
            unsupported,
        });
    }
    Ok(projects)
}

/// Adds `project` of `language` to `found`, or reports why it cannot be
/// added.
fn add<'language>(
    config: &Config,
    found: &mut BTreeMap<String, (FoundProject, &'language dyn Language)>,
    project: FoundProject,
    language: &'language dyn Language,
) -> Result<(), ProjectError> {
    if config
        .ignore
        .iter()
        .any(|ignored| inside(&project.path, ignored))
    {
        return Ok(());
    }
    let Some((first, first_language)) = found.get(&project.name) else {
        found.insert(project.name.clone(), (project, language));
        return Ok(());
    };
    if first.path != project.path {
        return Err(ProjectError::Duplicate {
            name: project.name,
            first: first.path.clone(),
            second: project.path,
        });
    }
    let chosen = config
        .projects
        .get(&project.name)
        .and_then(|written| written.lang.as_deref());
    match chosen {
        Some(lang) if lang == first_language.name() => Ok(()),
        Some(lang) if lang == language.name() => {
            found.insert(project.name.clone(), (project, language));
            Ok(())
        }
        _ => Err(ProjectError::TwoLanguages {
            name: project.name,
            path: project.path,
            first: first_language.name().to_owned(),
            second: language.name().to_owned(),
        }),
    }
}

/// Checks that each project that the file names exists.
fn check_names(
    config: &Config,
    found: &BTreeMap<String, (FoundProject, &dyn Language)>,
) -> Result<(), ProjectError> {
    for (name, written) in &config.projects {
        if !found.contains_key(name) {
            return Err(ProjectError::Unknown {
                name: name.clone(),
                key: format!("project.{name}"),
                fix: format!("remove [project.{name}], or add the manifest of {name}"),
            });
        }
        for (key, names) in [("needs", &written.needs), ("without", &written.without)] {
            if let Some(missing) = names.iter().find(|needed| !found.contains_key(*needed)) {
                return Err(ProjectError::Unknown {
                    name: missing.clone(),
                    key: format!("project.{name}.{key}"),
                    fix: format!("remove \"{missing}\" from project.{name}.{key}"),
                });
            }
        }
    }
    Ok(())
}

/// The links of `project`: those of its manifest to a project that was
/// found, less `without`, and those of `needs`.
fn needs(
    config: &Config,
    name: &str,
    project: &FoundProject,
    found: &BTreeMap<String, (FoundProject, &dyn Language)>,
) -> Vec<Link> {
    let written = config.projects.get(name);
    let without = written
        .map(|written| written.without.as_slice())
        .unwrap_or_default();
    let mut links: Vec<Link> = project
        .needs
        .iter()
        .filter(|link| {
            !without.contains(&link.name) && link.name != name && found.contains_key(&link.name)
        })
        .map(|link| Link {
            project: link.name.clone(),
            from: link.from.clone(),
        })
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
    links
}
