//! The question `tasks`: a task for each script of `package.json`.

use urepo_api::path as folder;
use urepo_api::{ExtensionError, FoundTask, TasksAnswer, TasksQuestion};
use urepo_sys::Sys;

use crate::manager::Manager;
use crate::package::{MANIFEST, Package};

/// The script that makes the files of a project.
const BUILD: &str = "build";

/// The folder that the script `build` writes.
const BUILD_OUTPUT: &str = "dist";

/// The script that runs the tests of a project.
const TEST: &str = "test";

/// The variable that holds the shard of a CI job, such as `1/2`.
const SHARD: &str = "UREPO_SHARD";

/// Programs that start the program after them, with at most one word of
/// their own between, such as `pnpm dlx`.
const LAUNCHERS: [&str; 4] = ["npx", "bunx", "pnpm", "yarn"];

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
    let root = &question.root;
    let project = &question.project;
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
    let tools: Vec<String> = manager
        .tools()
        .iter()
        .map(|tool| (*tool).to_owned())
        .collect();
    let tasks = package
        .scripts
        .iter()
        .filter(|(script, _)| is_task_name(script))
        .map(|(script, command)| FoundTask {
            name: script.clone(),
            run: vec![run(manager, script, command)],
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

/// The command of the task of `script`. The `test` script of a runner that
/// splits takes the shard of `UREPO_SHARD` when a CI job gives one.
fn run(manager: Manager, script: &str, command: &str) -> String {
    let plain = manager.run(script, "");
    let Some(runner) = (script == TEST).then(|| Runner::of(command)).flatten() else {
        return plain;
    };
    let flags = match runner {
        Runner::Vitest | Runner::Jest => format!("--shard=${SHARD} --passWithNoTests"),
        Runner::Playwright => format!("--shard=${SHARD}"),
    };
    let sharded = manager.run(script, &flags);
    let extra = sharded.strip_prefix(&plain).unwrap_or_default();
    format!("{plain}${{{SHARD}:+{extra}}}")
}

/// A test runner that takes `--shard=i/n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Runner {
    Vitest,
    Jest,
    Playwright,
}

impl Runner {
    /// The runner of a script that is one command of vitest, jest, or
    /// `playwright test`, or `None` for any other script. A flag at the end
    /// of a script of several commands reaches only the last one, so such a
    /// script cannot split.
    fn of(command: &str) -> Option<Self> {
        if ["&&", "||", ";", "|", "&"]
            .iter()
            .any(|part| command.contains(part))
        {
            return None;
        }
        let words: Vec<&str> = command
            .split_whitespace()
            .skip_while(|word| word.contains('='))
            .collect();
        let launched = words.first().is_some_and(|word| LAUNCHERS.contains(word));
        let start = usize::from(launched);
        let end = if launched { start + 2 } else { start + 1 };
        (start..end.min(words.len())).find_map(|at| match words[at].rsplit('/').next()? {
            "vitest" => Some(Self::Vitest),
            "jest" => Some(Self::Jest),
            "playwright" if words.get(at + 1) == Some(&"test") => Some(Self::Playwright),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runner_is_one_command_of_vitest_jest_or_playwright_test() {
        assert_eq!(Runner::of("vitest run"), Some(Runner::Vitest));
        assert_eq!(Runner::of("NODE_ENV=test jest --ci"), Some(Runner::Jest));
        assert_eq!(Runner::of("npx playwright test"), Some(Runner::Playwright));
        assert_eq!(Runner::of("pnpm exec vitest run"), Some(Runner::Vitest));
        assert_eq!(Runner::of("pnpm build vite"), None);
        assert_eq!(
            Runner::of("./node_modules/.bin/vitest"),
            Some(Runner::Vitest)
        );
        assert_eq!(Runner::of("playwright show-report"), None);
        assert_eq!(Runner::of("tsc && vitest run"), None);
        assert_eq!(Runner::of("node --test"), None);
    }

    #[test]
    fn a_test_that_splits_takes_the_shard_only_when_a_job_gives_one() {
        assert_eq!(
            run(Manager::Npm, "test", "vitest run"),
            "npm run test${UREPO_SHARD:+ -- --shard=$UREPO_SHARD --passWithNoTests}"
        );
        assert_eq!(
            run(Manager::Pnpm, "test", "playwright test"),
            "pnpm run test${UREPO_SHARD:+ --shard=$UREPO_SHARD}"
        );
        assert_eq!(run(Manager::Bun, "test", "bun test"), "bun run test");
        assert_eq!(
            run(Manager::YarnBerry, "e2e", "playwright test"),
            "yarn run e2e"
        );
    }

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
