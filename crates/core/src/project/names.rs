//! The names of the projects: the name of each folder, or the name that
//! `folder` of the file gives it.

use std::collections::{BTreeMap, BTreeSet};

use urepo_api::{Config, is_project_name};

use crate::project::error::ProjectError;

/// The folder of each `[project.<name>]` that writes `folder`, by folder,
/// with the name of its table.
///
/// # Errors
///
/// When the name of a table cannot be typed back, when two tables write one
/// folder, and when a folder holds no project of `found`.
pub(crate) fn written(
    config: &Config,
    found: &BTreeSet<&str>,
) -> Result<BTreeMap<String, String>, ProjectError> {
    let mut written: BTreeMap<String, String> = BTreeMap::new();
    for (name, project) in &config.projects {
        let Some(folder) = &project.folder else {
            continue;
        };
        let key = format!("project.{name}.folder");
        if !is_project_name(name) {
            return Err(ProjectError::File {
                line: config.line(&key),
                message: format!(
                    "project.{name} gives the folder {folder} the name {name}, which cannot be typed back: a name holds letters, digits, ., _, and -, and is not all"
                ),
                fix: format!("rename [project.{name}] with letters, digits, ., _, and -"),
            });
        }
        if let Some(first) = written.get(folder) {
            return Err(ProjectError::File {
                line: config.line(&key),
                message: format!("project.{first}.folder and {key} both name {folder}"),
                fix: format!("remove folder from [project.{first}] or from [project.{name}]"),
            });
        }
        if !found.contains(folder.as_str()) {
            return Err(ProjectError::File {
                line: config.line(&key),
                message: format!("{key} names {folder}, and no language finds a project there"),
                fix: format!(
                    "write the folder of a project in {key}, from the root of the repository, or remove it"
                ),
            });
        }
        written.insert(folder.clone(), name.clone());
    }
    Ok(written)
}

/// The name of the project in each folder of `paths`: the name that the
/// file writes for it in `written`, or the last name of its folder, or more
/// of its path when another folder ends the same way. The project at the
/// root takes `repository`, the name of the repository.
pub(crate) fn names<'path>(
    repository: &str,
    paths: impl Iterator<Item = &'path str>,
    written: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let paths: Vec<Vec<&str>> = paths
        .map(|path| path.split('/').collect::<Vec<&str>>())
        .collect();
    let ending = |parts: &[&'path str], length: usize| -> Option<String> {
        (length <= parts.len()).then(|| parts[parts.len() - length..].join("/"))
    };
    let mut endings: BTreeMap<String, usize> = BTreeMap::new();
    for parts in &paths {
        for length in 1..=parts.len() {
            if let Some(ending) = ending(parts, length) {
                *endings.entry(ending).or_default() += 1;
            }
        }
    }
    let mut names = BTreeMap::new();
    for parts in &paths {
        let path = parts.join("/");
        let name = if let Some(name) = written.get(&path) {
            name.clone()
        } else if path == "." {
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

/// Checks that the name of each folder project can be typed back, and that
/// no name that the file writes is the name of another folder project.
pub(crate) fn check(
    config: &Config,
    names: &BTreeMap<String, String>,
    written: &BTreeMap<String, String>,
) -> Result<(), ProjectError> {
    if let Some((path, name)) = names
        .iter()
        .find(|(path, name)| *path != "." && !is_project_name(name))
    {
        return Err(ProjectError::File {
            line: None,
            message: format!(
                "the folder {path} holds a project named {name}, which cannot be typed back: a name holds letters, digits, ., _, and -, and is not all"
            ),
            fix: format!(
                "rename the folder {path}, add \"{path}\" to ignore in urepo.toml, or give it a name with folder = \"{path}\" in a [project.<name>] table"
            ),
        });
    }
    for (folder, name) in written {
        if let Some((other, _)) = names
            .iter()
            .find(|(path, other)| *path != "." && *path != folder && *other == name)
        {
            return Err(ProjectError::File {
                line: config.line(&format!("project.{name}.folder")),
                message: format!(
                    "project.{name}.folder gives {folder} the name {name}, which the project in {other} has"
                ),
                fix: format!(
                    "rename [project.{name}], or give {other} another name with folder = \"{other}\""
                ),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use urepo_api::ProjectConfig;

    use super::*;

    fn named(paths: &[&str]) -> Vec<String> {
        let names = names("acme", paths.iter().copied(), &BTreeMap::new());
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

    #[test]
    fn a_folder_whose_name_cannot_be_typed_back_is_refused() {
        for folder in ["x:y", "p@q", "my app", "all"] {
            let names = BTreeMap::from([(folder.to_owned(), folder.to_owned())]);
            assert_eq!(
                check(&Config::default(), &names, &BTreeMap::new())
                    .unwrap_err()
                    .to_string(),
                format!(
                    "the folder {folder} holds a project named {folder}, which cannot be typed back: a name holds letters, digits, ., _, and -, and is not all\n  fix: rename the folder {folder}, add \"{folder}\" to ignore in urepo.toml, or give it a name with folder = \"{folder}\" in a [project.<name>] table"
                )
            );
        }
    }

    fn config(tables: &[(&str, &str)]) -> Config {
        let mut config = Config::default();
        for (line, (name, folder)) in tables.iter().enumerate() {
            config.projects.insert(
                (*name).to_owned(),
                ProjectConfig {
                    folder: Some((*folder).to_owned()),
                    ..ProjectConfig::default()
                },
            );
            config
                .lines
                .insert(format!("project.{name}.folder"), line + 10);
        }
        config
    }

    /// The names of `paths` after the tables of `tables`, or the error.
    fn renamed(tables: &[(&str, &str)], paths: &[&str]) -> Result<Vec<String>, String> {
        let config = config(tables);
        let found: BTreeSet<&str> = paths.iter().copied().collect();
        let written = written(&config, &found).map_err(|error| error.to_string())?;
        let names = names("acme", paths.iter().copied(), &written);
        check(&config, &names, &written).map_err(|error| error.to_string())?;
        Ok(paths.iter().map(|path| names[*path].clone()).collect())
    }

    #[test]
    fn folder_gives_the_project_in_that_folder_the_name_of_the_table() {
        assert_eq!(
            renamed(
                &[("fund-site", "apps/fund/apps/site")],
                &["apps/fund/apps/site", "web/site"]
            ),
            Ok(vec!["fund-site".to_owned(), "web/site".to_owned()])
        );
    }

    #[test]
    fn a_folder_with_no_project_two_tables_and_a_taken_name_are_refused() {
        assert_eq!(
            renamed(&[("x", "nowhere")], &["a"]).unwrap_err(),
            "urepo.toml:10: project.x.folder names nowhere, and no language finds a project there\n  fix: write the folder of a project in project.x.folder, from the root of the repository, or remove it"
        );
        assert_eq!(
            renamed(&[("x", "a"), ("y", "a")], &["a"]).unwrap_err(),
            "urepo.toml:11: project.x.folder and project.y.folder both name a\n  fix: remove folder from [project.x] or from [project.y]"
        );
        assert_eq!(
            renamed(&[("b", "a")], &["a", "b"]).unwrap_err(),
            "urepo.toml:10: project.b.folder gives a the name b, which the project in b has\n  fix: rename [project.b], or give b another name with folder = \"b\""
        );
        assert_eq!(
            renamed(&[("my app", "a")], &["a"]).unwrap_err(),
            "urepo.toml:10: project.my app gives the folder a the name my app, which cannot be typed back: a name holds letters, digits, ., _, and -, and is not all\n  fix: rename [project.my app] with letters, digits, ., _, and -"
        );
    }
}
