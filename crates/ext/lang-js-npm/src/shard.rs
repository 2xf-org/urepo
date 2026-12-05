//! The question `shard`: a `test` that runs vitest, jest, or Playwright
//! takes one shard with `--shard=i/n`.

use urepo_api::{ExtensionError, ShardAnswer, ShardQuestion};
use urepo_sys::Sys;

use crate::tasks;

/// Programs that start the program after them, with at most one word of
/// their own between, such as `pnpm dlx`.
const LAUNCHERS: [&str; 4] = ["npx", "bunx", "pnpm", "yarn"];

/// Answers `shard` for the task of `question`. The command of a script,
/// such as `npm run test`, splits when its script runs a runner that splits.
/// Any other command splits when it runs such a runner itself.
pub(crate) fn shard(
    sys: &dyn Sys,
    question: &ShardQuestion,
) -> Result<ShardAnswer, ExtensionError> {
    let part = format!("{}/{}", question.shard, question.shards);
    let [command] = question.run.as_slice() else {
        return Ok(cannot_split(&question.run.join(" && ")));
    };
    let (package, manager) = tasks::read(sys, &question.root, &question.project)?;
    let script = package
        .scripts
        .iter()
        .find(|(name, _)| manager.run(name, "") == *command);
    let runner = match script {
        Some((_, text)) => Runner::of(text),
        None => Runner::of(command),
    };
    let Some(runner) = runner else {
        return Ok(cannot_split(command));
    };
    let flags = runner.flags(&part);
    Ok(ShardAnswer::Run(vec![match script {
        Some((name, _)) => manager.run(name, &flags),
        None => format!("{command} {flags}"),
    }]))
}

fn cannot_split(command: &str) -> ShardAnswer {
    ShardAnswer::CannotSplit {
        reason: format!("{command} runs no vitest, jest, or playwright test alone"),
        fix: "run vitest, jest, or playwright test as the one command of the test script"
            .to_owned(),
    }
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

impl Runner {
    /// The flags that run the shard `part`, such as `1/2`. A shard of vitest
    /// or jest can hold no test file, and still passes.
    fn flags(self, part: &str) -> String {
        match self {
            Self::Vitest | Self::Jest => format!("--shard={part} --passWithNoTests"),
            Self::Playwright => format!("--shard={part}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_api::FoundProject;
    use urepo_sys::sim::World;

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

    fn asked(files: &[(&str, &str)], run: &[&str]) -> ShardAnswer {
        let mut world = World::new(1);
        for (path, text) in files {
            world.files_mut().write(format!("/work/acme/{path}"), *text);
        }
        let question = ShardQuestion {
            root: PathBuf::from("/work/acme"),
            project: FoundProject {
                path: "c".to_owned(),
                workspace: "c".to_owned(),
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
            .unwrap()
    }

    #[test]
    fn a_test_script_of_a_runner_that_splits_takes_the_shard() {
        let npm = [("c/package.json", r#"{"scripts": {"test": "vitest run"}}"#)];
        assert_eq!(
            asked(&npm, &["npm run test"]),
            ShardAnswer::Run(vec![
                "npm run test -- --shard=1/2 --passWithNoTests".to_owned()
            ])
        );
        let pnpm = [
            (
                "c/package.json",
                r#"{"scripts": {"e2e": "playwright test"}}"#,
            ),
            ("c/pnpm-lock.yaml", ""),
        ];
        assert_eq!(
            asked(&pnpm, &["pnpm run e2e"]),
            ShardAnswer::Run(vec!["pnpm run e2e --shard=1/2".to_owned()])
        );
        assert_eq!(
            asked(&npm, &["npx jest --ci"]),
            ShardAnswer::Run(vec![
                "npx jest --ci --shard=1/2 --passWithNoTests".to_owned()
            ])
        );
    }

    #[test]
    fn a_test_of_another_runner_or_of_several_commands_cannot_split() {
        let files = [("c/package.json", r#"{"scripts": {"test": "node --test"}}"#)];
        for run in [&["npm run test"][..], &["vitest run", "eslint ."][..]] {
            let answer = asked(&files, run);
            assert!(
                matches!(&answer, ShardAnswer::CannotSplit { reason, fix }
                    if reason.contains("runs no vitest") && fix.contains("test script")),
                "{answer:?}"
            );
        }
    }
}
