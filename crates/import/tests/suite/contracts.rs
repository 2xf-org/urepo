//! The contracts of `urepo-import`: the JSON of its view, and the sentence
//! and exit status of each of its errors.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use urepo_core::config::{ConfigError, Problem, ProblemKind};
use urepo_core::model::{DryRun, ToolName};
use urepo_core::{ExitStatus, Fault};
use urepo_import::{ImportError, ImportRequest};
use urepo_sys::sim::World;

use crate::support::{golden, session};

#[test]
fn the_view_of_a_dry_run() {
    let mut world = World::new(1);
    world.files_mut().write(
        "/w/.urepo/urepo.toml",
        "[workspace]\nname = \"w\"\nurepo = \"0.1.0\"\n",
    );
    world.files_mut().write(
        "/w/mise.toml",
        r#"[tools]
node = "24.18.0"
ruby = "3.3.0"

[env]
MODE = "test"

[tasks.build]
description = "Build it"
run = "npm run build"
sources = ["src/**"]
outputs = ["dist/**"]

[tasks.lint]
run = "npm run lint"
depends = ["build"]

[tasks.watch]
run = "npm run watch"
raw = true
"#,
    );
    let tools: Vec<ToolName> = ["node", "python"]
        .iter()
        .map(|name| name.parse().expect("a tool name"))
        .collect();
    let projects: Vec<String> = Vec::new();
    let import = world
        .run(async |sys| {
            let request = ImportRequest {
                projects: &projects,
                folders: &[],
                known_tools: &tools,
                dry_run: DryRun::On,
            };
            urepo_import::mise(&session::at(sys, Path::new("/w")), &request)
        })
        .finished()
        .expect("the run is not killed")
        .expect("the import plans");
    let mut text = serde_json::to_string_pretty(&import).expect("a view is JSON");
    text.push('\n');
    golden::assert_golden("import-dry-run.json", &text);
}

/// `golden/errors.txt`: the sentence and the exit status of one instance of
/// every variant.
#[test]
fn the_text_and_exit_status_of_every_error() {
    let problems = vec![
        Problem {
            line: Some(3),
            kind: ProblemKind::UnknownKey {
                key: "task.build.inptus".to_owned(),
                nearest: Some("inputs".to_owned()),
            },
        },
        Problem {
            line: None,
            kind: ProblemKind::Missing {
                key: "project.name".to_owned(),
            },
        },
    ];
    let errors = [
        (
            "NoMise",
            ImportError::NoMise {
                path: PathBuf::from("/w/mise.toml"),
            },
        ),
        (
            "NotToml",
            ImportError::NotToml {
                path: PathBuf::from("/w/mise.toml"),
                reason: "expected `=` at line 2".to_owned(),
            },
        ),
        (
            "Invalid",
            ImportError::Invalid {
                path: PathBuf::from("/w/.urepo/urepo.toml"),
                problems,
            },
        ),
        (
            "Io",
            ImportError::Io {
                path: PathBuf::from("/w/.urepo/urepo.toml"),
                source: urepo_sys::Error::File {
                    action: "read",
                    path: PathBuf::from("/w/.urepo/urepo.toml"),
                    reason: "permission denied".to_owned(),
                },
            },
        ),
        (
            "Workspace",
            ImportError::Workspace(
                ConfigError::NoWorkspace {
                    start: PathBuf::from("/w"),
                }
                .into(),
            ),
        ),
    ];
    let mut text = String::new();
    for (name, error) in errors {
        writeln!(
            text,
            "## {name} exit {}\n{error}\n",
            error.exit_status().code()
        )
        .expect("a string");
    }
    golden::assert_golden("errors.txt", &text);
    assert_eq!(
        ImportError::NoMise {
            path: PathBuf::from("/w/mise.toml")
        }
        .exit_status(),
        ExitStatus::Invalid
    );
}
