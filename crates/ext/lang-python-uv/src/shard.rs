//! The question `shard`: a task that runs pytest takes one shard of its tests
//! with pytest-split.

use urepo_api::path as folder;
use urepo_api::{ExtensionError, ShardAnswer, ShardQuestion};
use urepo_sys::Sys;

use crate::lock::{LOCKFILE, Lock};
use crate::pyproject::{self, MANIFEST};

/// The package that splits the tests of pytest.
const PLUGIN: &str = "pytest-split";

/// Answers `shard`: each command that runs pytest gets the arguments of
/// pytest-split for the shard, when the project can reach pytest-split.
pub(crate) fn shard(
    sys: &dyn Sys,
    question: &ShardQuestion,
) -> Result<ShardAnswer, ExtensionError> {
    if !question.run.iter().any(|command| runs_pytest(command)) {
        return Ok(ShardAnswer::CannotSplit {
            reason: "its command does not run pytest".to_owned(),
            fix: "run its tests with pytest".to_owned(),
        });
    }
    if !reaches_plugin(sys, question)? {
        return Ok(ShardAnswer::CannotSplit {
            reason: format!("{PLUGIN} is not in {LOCKFILE}"),
            fix: format!("uv add --dev {PLUGIN}"),
        });
    }
    let arguments = format!("--splits {} --group {}", question.shards, question.shard);
    let run = question
        .run
        .iter()
        .map(|command| {
            if runs_pytest(command) {
                format!("{command} {arguments}")
            } else {
                command.clone()
            }
        })
        .collect();
    Ok(ShardAnswer::Run(run))
}

/// Whether `command` starts pytest, such as `uv run --locked pytest -q` or
/// `python -m pytest`.
fn runs_pytest(command: &str) -> bool {
    command
        .split_whitespace()
        .any(|word| word == "pytest" || word.ends_with("/pytest"))
}

/// Whether the project reaches pytest-split in the lock of its workspace.
/// When the lock cannot tell what the project uses, any entry of
/// pytest-split counts.
fn reaches_plugin(sys: &dyn Sys, question: &ShardQuestion) -> Result<bool, ExtensionError> {
    let project = &question.project;
    let Some(name) = pyproject::read(sys, &question.root, &project.path)?
        .and_then(|manifest| manifest.project)
        .map(|project| project.name)
    else {
        let path = folder::join(&project.path, MANIFEST);
        return Err(ExtensionError::new(format!(
            "{path} has no [project] table\n  fix: add [project] with its name to {path}"
        )));
    };
    let root = pyproject::read(sys, &question.root, &project.workspace)?
        .map(|manifest| manifest.root_requirements())
        .unwrap_or_default();
    let lockfile = question
        .root
        .join(folder::join(&project.workspace, LOCKFILE));
    let Some(lock) = sys
        .read(&lockfile)
        .ok()
        .and_then(|bytes| Lock::parse(&String::from_utf8_lossy(&bytes)))
    else {
        return Ok(false);
    };
    Ok(match lock.used(&name, &root) {
        Some(used) => used.has(PLUGIN),
        None => lock.has(PLUGIN),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_api::FoundProject;
    use urepo_sys::sim::World;

    use super::*;

    const ROOT: &str = "[tool.uv.workspace]\nmembers = [\"packages/*\"]\n\n[dependency-groups]\ndev = [\"pytest\", \"pytest-split\"]\n";

    const LOCK: &str = r#"version = 1

[[package]]
name = "api"
version = "0.1.0"
source = { editable = "packages/api" }

[[package]]
name = "pytest"
version = "8.4.0"
source = { registry = "https://pypi.org/simple" }

[[package]]
name = "pytest-split"
version = "0.10.0"
source = { registry = "https://pypi.org/simple" }
"#;

    fn ask(world: &mut World, run: &[&str]) -> Result<ShardAnswer, ExtensionError> {
        let question = ShardQuestion {
            root: PathBuf::from("/work/acme"),
            project: FoundProject {
                path: "packages/api".to_owned(),
                workspace: ".".to_owned(),
                needs: Vec::new(),
                locked: None,
                failure: None,
            },
            run: run.iter().map(|command| (*command).to_owned()).collect(),
            shard: 1,
            shards: 2,
        };
        world
            .run(async |sys| shard(sys, &question))
            .finished()
            .unwrap()
    }

    fn repository(root: &str, lock: Option<&str>) -> World {
        let mut world = World::new(1);
        let files = world.files_mut();
        files.write("/work/acme/pyproject.toml", root);
        files.write(
            "/work/acme/packages/api/pyproject.toml",
            "[project]\nname = \"api\"\n",
        );
        if let Some(lock) = lock {
            files.write("/work/acme/uv.lock", lock);
        }
        world
    }

    #[test]
    fn a_pytest_command_takes_its_shard_from_pytest_split() {
        let mut world = repository(ROOT, Some(LOCK));
        assert_eq!(
            ask(&mut world, &["uv run --locked pytest -q", "echo done"]),
            Ok(ShardAnswer::Run(vec![
                "uv run --locked pytest -q --splits 2 --group 1".to_owned(),
                "echo done".to_owned(),
            ]))
        );
    }

    #[test]
    fn a_task_cannot_split_without_pytest_split_in_the_lock() {
        let cannot = Ok(ShardAnswer::CannotSplit {
            reason: "pytest-split is not in uv.lock".to_owned(),
            fix: "uv add --dev pytest-split".to_owned(),
        });
        let without = LOCK.replace("name = \"pytest-split\"", "name = \"pytest-cov\"");
        let mut world = repository(ROOT, Some(&without));
        assert_eq!(ask(&mut world, &["uv run --locked pytest"]), cannot);
        let mut world = repository(ROOT, None);
        assert_eq!(ask(&mut world, &["uv run --locked pytest"]), cannot);
    }

    #[test]
    fn a_package_that_the_project_does_not_reach_does_not_split_it() {
        let root = ROOT.replace(", \"pytest-split\"", "");
        let mut world = repository(&root, Some(LOCK));
        assert!(matches!(
            ask(&mut world, &["uv run --locked pytest"]),
            Ok(ShardAnswer::CannotSplit { .. })
        ));
    }

    #[test]
    fn a_task_that_does_not_run_pytest_cannot_split() {
        let mut world = repository(ROOT, Some(LOCK));
        assert_eq!(
            ask(&mut world, &["uv run --locked ruff check ."]),
            Ok(ShardAnswer::CannotSplit {
                reason: "its command does not run pytest".to_owned(),
                fix: "run its tests with pytest".to_owned(),
            })
        );
    }
}
