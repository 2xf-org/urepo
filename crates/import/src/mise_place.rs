//! Which project and task name a mise task becomes.

use urepo_core::model::{TaskName, relative_path};

/// The project and the name of a translated task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The project's folder, relative to the workspace root; empty for the
    /// root project.
    pub(crate) folder: String,
    /// The task's name in the project.
    pub(crate) name: TaskName,
    /// Whether the task runs in another folder than mise ran it: the name
    /// put it in a project below the root.
    pub(crate) moved: bool,
    /// Whether the name is not the mise name's last part, because a colon in
    /// a root task's name became `-`.
    pub(crate) renamed: bool,
}

/// Where the mise task `name` of the `mise.toml` in `source` goes.
///
/// A task of a project's own `mise.toml` (`source` not empty) belongs to that
/// project. A task of the workspace's `mise.toml` belongs to the project its
/// `dir` names, or else the project its name names: `packages:core:test` is
/// the task `test` of `packages/core`. When `dir` and a project in the name
/// both appear, they agree. A task that names no project belongs to the root
/// project, and a colon in its name becomes `-`, since urepo reads a colon
/// as a project and then a task: `policy:docs` is the root task
/// `policy-docs`.
///
/// # Errors
///
/// Why the task has no place.
pub(crate) fn place(
    name: &str,
    dir: Option<&str>,
    source: &str,
    projects: &[String],
) -> Result<Place, String> {
    let (prefix, last) = match name.rsplit_once(':') {
        Some((prefix, last)) => (prefix.replace(':', "/"), last),
        None => (String::new(), name),
    };
    let named = projects.contains(&prefix).then_some(prefix.as_str());
    let (folder, task, moved) = if let Some(dir) = dir {
        let folder = join(source, dir);
        if !projects.contains(&folder) {
            return Err(format!(
                "`dir` `{dir}` is not the folder of a project: make it a project, or write the task in the project that owns the folder"
            ));
        }
        if let Some(named) = named
            && named != folder
        {
            return Err(format!(
                "the name is in the project `{named}`, and `dir` is the project `{folder}`: write the task in one of them"
            ));
        }
        (folder, last.to_owned(), false)
    } else if !source.is_empty() {
        if !projects.iter().any(|project| project == source) {
            return Err(format!("`{source}` is not the folder of a project"));
        }
        (source.to_owned(), name.replace(':', "-"), false)
    } else if let Some(named) = named {
        (named.to_owned(), last.to_owned(), true)
    } else {
        (String::new(), name.replace(':', "-"), false)
    };
    let renamed = task != last && task != name;
    let task_name = task
        .parse()
        .map_err(|error: urepo_core::model::NameError| {
            format!("`{task}` is not a task name: {}", error.reason)
        })?;
    Ok(Place {
        folder,
        name: task_name,
        moved,
        renamed,
    })
}

/// `dir` below `source`, without `./` or a trailing `/`.
fn join(source: &str, dir: &str) -> String {
    relative_path::join(source, dir.trim_start_matches("./").trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projects() -> Vec<String> {
        ["packages/core", "apps/service/console"]
            .map(str::to_owned)
            .to_vec()
    }

    #[test]
    fn a_name_with_colons_names_its_project() {
        let place = place("packages:core:test", None, "", &projects()).expect("a place");
        assert_eq!(place.folder, "packages/core");
        assert_eq!(place.name.as_str(), "test");
        assert!(place.moved);
    }

    #[test]
    fn dir_names_the_project_and_the_last_part_names_the_task() {
        let place = place(
            "console:check",
            Some("apps/service/console"),
            "",
            &projects(),
        )
        .expect("a place");
        assert_eq!(place.folder, "apps/service/console");
        assert_eq!(place.name.as_str(), "check");
        assert!(!place.moved);
    }

    #[test]
    fn a_task_of_no_project_goes_to_the_root_and_its_colons_become_dashes() {
        let plain = place("build", None, "", &projects()).expect("a place");
        assert_eq!((plain.folder.as_str(), plain.name.as_str()), ("", "build"));
        assert!(!plain.renamed);
        let colons = place("policy:rust:format", None, "", &projects()).expect("a place");
        assert_eq!(colons.name.as_str(), "policy-rust-format");
        assert!(colons.renamed);
    }

    #[test]
    fn a_task_of_a_project_file_belongs_to_the_project() {
        let place = place("test", None, "packages/core", &projects()).expect("a place");
        assert_eq!(place.folder, "packages/core");
    }

    #[test]
    fn a_name_and_a_dir_of_different_projects_are_refused() {
        let result = place(
            "packages:core:test",
            Some("apps/service/console"),
            "",
            &projects(),
        );
        assert!(result.is_err());
    }

    #[test]
    fn a_dir_that_is_no_project_is_refused() {
        assert!(place("serve", Some("tools/other"), "", &projects()).is_err());
    }
}
