//! The question `tasks`: a task for each script of `package.json`.

use std::path::Path;
use urepo_api::path as folder;
use urepo_api::{ExtensionError, FoundProject, FoundTask, TasksAnswer, TasksQuestion};
use urepo_sys::Sys;

use crate::manager::Manager;
use crate::package::{MANIFEST, Package};

/// The script that makes the files of a project.
const BUILD: &str = "build";

/// The folder that the script `build` writes.
const BUILD_OUTPUT: &str = "dist";

/// The script that runs the tests of a project.
const TEST: &str = "test";

/// The characters of a script whose name is a task name.
fn is_task_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "._-".contains(character))
}

/// Answers `tasks` for the project of `question`.
pub(crate) fn tasks(
    sys: &dyn Sys,
    question: &TasksQuestion,
) -> Result<TasksAnswer, ExtensionError> {
    let (package, manager) = read(sys, &question.root, &question.project)?;
    let path = folder::join(&question.project.path, MANIFEST);
    let tools: Vec<String> = manager
        .tools()
        .iter()
        .map(|tool| (*tool).to_owned())
        .collect();
    let tasks = package
        .scripts
        .iter()
        .filter(|(script, _)| is_task_name(script))
        .map(|(script, _)| FoundTask {
            name: script.clone(),
            run: vec![manager.run(script, "")],
            after: if script == BUILD || script == TEST {
                vec![format!("^{script}")]
            } else {
                Vec::new()
            },
            outputs: if script == BUILD {
                vec![BUILD_OUTPUT.to_owned()]
            } else {
                Vec::new()
            },
            from: path.clone(),
            tools: tools.clone(),
            together: None,
        })
        .collect();
    Ok(TasksAnswer { tasks })
}

/// The `package.json` of `project`, and the package manager of its
/// workspace.
pub(crate) fn read(
    sys: &dyn Sys,
    root: &Path,
    project: &FoundProject,
) -> Result<(Package, Manager), ExtensionError> {
    let path = folder::join(&project.path, MANIFEST);
    let Some(package) = Package::read(sys, root, &path)? else {
        return Err(ExtensionError::new(format!(
            "{path} is gone\n  fix: run the command again, so urepo finds the projects again"
        )));
    };
    let workspace = if project.workspace == project.path {
        None
    } else {
        Package::read(sys, root, &folder::join(&project.workspace, MANIFEST))?
    };
    let manager = Manager::of(
        sys,
        root,
        &project.workspace,
        workspace.as_ref().or(Some(&package)),
    );
    Ok((package, manager))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_script_whose_name_is_a_task_name_is_a_task() {
        for name in ["test", "build.css", "e2e_ci", "lint-fix", "A1"] {
            assert!(is_task_name(name), "{name}");
        }
        for name in [
            "",
            ".",
            "..",
            "../../x",
            "test:unit",
            "a/b",
            "my script",
            "a\\b",
        ] {
            assert!(!is_task_name(name), "{name}");
        }
    }
}
