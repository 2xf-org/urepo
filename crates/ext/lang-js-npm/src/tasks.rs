//! The question `tasks`: a task for each script of `package.json`.

use std::collections::BTreeMap;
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

/// The task name of the script `script`: its name with each `:` written as
/// `.`, such as `test.unit` for `test:unit`. `None` when the name holds
/// another character that is not a letter, a digit, `.`, `_`, or `-`.
fn task_name(script: &str) -> Option<String> {
    let name = script.replace(':', ".");
    is_task_name(&name).then_some(name)
}

/// The scripts of `package` that are tasks, by task name. Two scripts that
/// have one task name are both left out.
fn named(package: &Package) -> BTreeMap<String, &String> {
    let mut named: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for script in package.scripts.keys() {
        if let Some(name) = task_name(script) {
            named.entry(name).or_default().push(script);
        }
    }
    named
        .into_iter()
        .filter_map(|(name, scripts)| match scripts.as_slice() {
            [script] => Some((name, *script)),
            _ => None,
        })
        .collect()
}

/// Whether `name` is a task name.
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
    let tasks = named(&package)
        .into_iter()
        .map(|(name, script)| FoundTask {
            run: vec![manager.run(script, "")],
            after: if name == BUILD || name == TEST {
                vec![format!("^{name}")]
            } else {
                Vec::new()
            },
            outputs: if name == BUILD {
                vec![BUILD_OUTPUT.to_owned()]
            } else {
                Vec::new()
            },
            name,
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
        for name in ["", ".", "..", "../../x", "a/b", "my script", "a\\b"] {
            assert!(!is_task_name(name), "{name}");
        }
    }

    #[test]
    fn a_colon_in_a_script_name_is_a_dot_in_its_task_name() {
        assert_eq!(task_name("test:unit").as_deref(), Some("test.unit"));
        assert_eq!(task_name("lint:fix:css").as_deref(), Some("lint.fix.css"));
        assert_eq!(task_name("::"), None);
        assert_eq!(task_name("a:/b"), None);
    }

    #[test]
    fn two_scripts_of_one_task_name_are_both_left_out() {
        let package: Package = serde_json::from_str(
            r#"{"scripts": {"test:unit": "a", "test.unit": "b", "lint:css": "c", "my script": "d"}}"#,
        )
        .unwrap();
        let named: Vec<(String, &str)> = named(&package)
            .into_iter()
            .map(|(name, script)| (name, script.as_str()))
            .collect();
        assert_eq!(named, [("lint.css".to_owned(), "lint:css")]);
    }
}
