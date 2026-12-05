//! The question `tasks`: `build`, `test`, `lint`, and `format` of one crate.

use urepo_api::path as folder;
use urepo_api::{ExtensionError, FoundTask, TasksAnswer, TasksQuestion, Together};
use urepo_sys::{Error, Sys};

use crate::find::MANIFEST;
use crate::manifest::Manifest;

/// The language that each task comes from.
const LANG: &str = "rust";

/// The place in a command where urepo puts the words after `--` of
/// `urepo run`.
const PASSED: &str = "{passed}";

/// The tool that the `test` task reads when it runs one shard.
const NEXTEST: &str = "cargo-nextest";

/// Answers `tasks` for the crate of `question`.
pub(crate) fn tasks(
    sys: &dyn Sys,
    question: &TasksQuestion,
) -> Result<TasksAnswer, ExtensionError> {
    let crate_folder = &question.project.path;
    let path = folder::join(crate_folder, MANIFEST);
    let bytes = sys.read(&question.root.join(&path)).map_err(|error| {
        ExtensionError::new(format!(
            "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
        ))
    })?;
    let manifest: Manifest =
        toml_edit::de::from_str(&String::from_utf8_lossy(&bytes)).map_err(|error| {
            ExtensionError::new(format!(
                "{path} cannot be read: {error}\n  fix: correct {path}"
            ))
        })?;
    let Some(package) = manifest.package else {
        return Ok(TasksAnswer::default());
    };
    let library = manifest.lib.is_some() || exists(sys, question, "src/lib.rs")?;
    let name = &package.name;
    let task =
        |task: &str, run: String, after: &str, tools: &[&str], together: &str, failed| FoundTask {
            name: task.to_owned(),
            run: vec![run],
            after: [after]
                .into_iter()
                .filter(|after| !after.is_empty())
                .map(str::to_owned)
                .collect(),
            outputs: Vec::new(),
            from: LANG.to_owned(),
            tools: tools.iter().map(|tool| (*tool).to_owned()).collect(),
            together: Some(Together {
                run: vec![together.to_owned()],
                each: format!("-p {name}"),
                failed,
            }),
        };
    Ok(TasksAnswer {
        tasks: vec![
            task(
                "build",
                format!("cargo build --locked -p {name} --all-targets {PASSED}"),
                "^build",
                &[],
                "cargo build --locked {each} --all-targets {passed}",
                None,
            ),
            task(
                "test",
                test(name, library),
                "^test",
                &[NEXTEST],
                "cargo test --locked --no-fail-fast {each} -- {passed}",
                Some(format!("`-p {name} ")),
            ),
            task(
                "lint",
                format!("cargo clippy --locked -p {name} --all-targets {PASSED} -- -D warnings"),
                "",
                &[],
                "cargo clippy --locked {each} --all-targets {passed} -- -D warnings",
                None,
            ),
            task(
                "format",
                format!("cargo fmt -p {name} --check {PASSED}"),
                "",
                &[],
                "cargo fmt {each} --check {passed}",
                None,
            ),
        ],
    })
}

/// The command of `test` for the crate `name`. Without `UREPO_SHARD`, it runs
/// `cargo test`. With `UREPO_SHARD`, such as `1/2`, it runs that slice of the
/// tests with `cargo nextest`, and the first shard of a library also runs its
/// doctests, which `cargo nextest` does not run. The words after `--` of
/// `urepo run` go to the tests, after the `--` of Cargo.
fn test(name: &str, library: bool) -> String {
    let doctests = if library {
        format!(
            " && if [ \"${{UREPO_SHARD%/*}}\" = 1 ]; then cargo test --locked -p {name} --doc -- {PASSED}; fi"
        )
    } else {
        String::new()
    };
    format!(
        "if [ -z \"$UREPO_SHARD\" ]; then cargo test --locked -p {name} -- {PASSED}; else cargo nextest run --locked -p {name} --no-tests=pass --partition \"slice:$UREPO_SHARD\" -- {PASSED}{doctests}; fi"
    )
}

/// Whether `file`, from the folder of the crate, is there.
fn exists(sys: &dyn Sys, question: &TasksQuestion, file: &str) -> Result<bool, ExtensionError> {
    let path = folder::join(&question.project.path, file);
    sys.metadata(&question.root.join(&path))
        .map(|metadata| metadata.is_some())
        .map_err(|error: Error| {
            ExtensionError::new(format!(
                "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
            ))
        })
}
