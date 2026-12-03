//! The local extension, built from extension files: Listing 9, and commands
//! that answer with the messages of Listing 13.

use std::path::Path;

use serde_json::{Value, json};
use urepo_core::config::ExtensionFile;
use urepo_core::extension::{
    ApplyRequest, CurrentRequest, Extension, ExtensionError, InstancesRequest, MessageVersion,
    PlanRequest, Question,
};
use urepo_core::{ExitStatus, Fault};
use urepo_ext::Local;
use urepo_sys::Input;
use urepo_sys::sim::{Behaviour, World};

use crate::support::questions::{ROOT, commands, discover, inputs, tasks, world};

/// Listing 9, `.urepo/extensions/cmake.toml`.
const CMAKE: &str = r#"
[extension]
name   = "cmake"
schema = 1

[detect]
file = "CMakeLists.txt"       # a folder with this is a project

[task.build]
run      = ["cmake -B build -S .", "cmake --build build"]
inputs   = ["**/*.{c,cc,cpp,h,hpp}", "CMakeLists.txt"]
outputs  = ["build/**"]
platform = "host"
local    = true               # CMake records absolute paths

[task.test]
run   = "ctest --test-dir build"
after = ["build"]
"#;

/// An extension file that names one command for each question.
const COMMANDS: &str = r#"
[extension]
name   = "cloud"
schema = 1

[commands]
discover  = "ext/discover"
tasks     = "ext/tasks"
inputs    = "ext/inputs"
instances = "ext/instances"
current   = "ext/current"
plan      = "ext/plan"
apply     = "ext/apply"
"#;

fn local(source: &str) -> Local {
    let file = ExtensionFile::parse(source).expect("the extension file is valid");
    Local::new(file, Path::new(ROOT))
}

/// A world where each script answers the one request, a JSON document that
/// it reads on its standard input, with the given answer, and exits with
/// status 1 and says so on any other request.
fn world_answering(script: &'static str, request: Value, answer: &'static str) -> World {
    let mut world = world();
    world.process(move |invocation| {
        if invocation.script() != Some(script) || invocation.folder() != Path::new(ROOT) {
            return None;
        }
        let Input::Bytes(bytes) = &invocation.command.input else {
            return Some(Behaviour::exit(1).stderr("the request is not on the standard input"));
        };
        let read: Option<Value> = serde_json::from_slice(bytes).ok();
        Some(if read.as_ref() == Some(&request) {
            Behaviour::exit(0).stdout(answer)
        } else {
            Behaviour::exit(1).stderr(format!(
                "unexpected request {}",
                String::from_utf8_lossy(bytes)
            ))
        })
    });
    world
}

#[test]
fn a_folder_with_the_detection_file_is_a_project() {
    let mut world = world();
    let files = world.files_mut();
    files.write("/work/CMakeLists.txt", "");
    files.write("/work/libs/a/CMakeLists.txt", "");
    files.write("/work/libs/b/CMakeLists.txt", "");
    files.write("/work/libs/c/README.md", "");
    let answer = discover(&mut world, &local(CMAKE)).unwrap().unwrap();
    let paths: Vec<&str> = answer
        .projects
        .iter()
        .map(|project| project.path.as_str())
        .collect();
    assert_eq!(paths, [".", "libs/a", "libs/b"]);
    assert!(
        answer
            .projects
            .iter()
            .all(|project| project.depends.is_empty())
    );
    assert_eq!(
        answer.read,
        [
            "CMakeLists.txt",
            "libs/a/CMakeLists.txt",
            "libs/b/CMakeLists.txt"
        ]
    );
}

#[test]
fn detection_does_not_enter_git_urepo_or_ignored_folders() {
    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/.gitignore",
        "build/\n/third_party\n*.generated\n!keep.generated\n# libs/c\n",
    );
    files.write("/work/libs/a/CMakeLists.txt", "");
    files.write("/work/libs/a/.gitignore", "scratch\n");
    files.write("/work/libs/a/scratch/CMakeLists.txt", "");
    files.write("/work/libs/a/deep/scratch/CMakeLists.txt", "");
    files.write("/work/libs/c/CMakeLists.txt", "");
    files.write("/work/build/CMakeLists.txt", "");
    files.write("/work/libs/build/CMakeLists.txt", "");
    files.write("/work/third_party/CMakeLists.txt", "");
    files.write("/work/libs/third_party/CMakeLists.txt", "");
    files.write("/work/x.generated/CMakeLists.txt", "");
    files.write("/work/keep.generated/CMakeLists.txt", "");
    files.write("/work/.git/modules/CMakeLists.txt", "");
    files.write("/work/.urepo/extensions/CMakeLists.txt", "");
    files.write("/work/node_modules/pkg/CMakeLists.txt", "");
    let answer = discover(&mut world, &local(CMAKE)).unwrap().unwrap();
    let paths: Vec<&str> = answer
        .projects
        .iter()
        .map(|project| project.path.as_str())
        .collect();
    assert_eq!(
        paths,
        ["keep.generated", "libs/a", "libs/c", "libs/third_party"],
        "`build/` ignores every folder of that name, `/third_party` only the root's, \
         `scratch` ignores the folder at any depth below its `.gitignore`"
    );
    assert!(answer.read.contains(&".gitignore".to_owned()));
    assert!(answer.read.contains(&"libs/a/.gitignore".to_owned()));
}

#[test]
fn the_task_tables_are_supplied_as_written() {
    let mut world = world();
    let answer = tasks(&mut world, &local(CMAKE), "libs/a").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            (
                "build".to_owned(),
                vec![
                    "cmake -B build -S .".to_owned(),
                    "cmake --build build".to_owned()
                ]
            ),
            ("test".to_owned(), vec!["ctest --test-dir build".to_owned()]),
        ]
    );
    let build = answer.tasks.values().next().unwrap();
    assert_eq!(build.local, Some(true));
    assert_eq!(build.outputs.as_deref(), Some(&["build/**".to_owned()][..]));
    let test = answer.tasks.values().nth(1).unwrap();
    assert_eq!(test.after.as_ref().map(Vec::len), Some(1));
}

#[test]
fn the_file_has_the_name_and_schema_it_declares() {
    let extension = local(CMAKE);
    assert_eq!(extension.name().as_str(), "cmake");
    assert_eq!(extension.schema(), 1);
}

#[test]
fn a_question_without_a_command_is_not_answered() {
    let mut world = world();
    let extension = local(CMAKE);
    assert_eq!(
        inputs(&mut world, &extension, "libs/a:build").unwrap(),
        None
    );
    let request = InstancesRequest {
        v: MessageVersion,
        project: "hub".parse().unwrap(),
        environment: "prod".parse().unwrap(),
    };
    let answer = world.run(async |sys| extension.instances(sys, &request).await);
    assert_eq!(answer.finished().unwrap().unwrap(), None);
}

#[test]
fn a_file_without_detection_or_tasks_finds_nothing() {
    let mut world = world();
    let extension = local(COMMANDS.split("[commands]").next().unwrap());
    assert_eq!(discover(&mut world, &extension).unwrap(), None);
    assert_eq!(tasks(&mut world, &extension, "hub").unwrap(), None);
}

#[test]
fn a_discover_command_answers_listing_13() {
    let request = json!({"v": 1, "ask": "discover", "root": "/work"});
    let answer = r#"{"v":1,"read":["Cargo.toml","Cargo.lock"],
        "projects":[{"path":"packages/core","depends":[]}]}"#;
    let mut world = world_answering("ext/discover", request, answer);
    let answer = discover(&mut world, &local(COMMANDS)).unwrap().unwrap();
    assert_eq!(answer.read, ["Cargo.toml", "Cargo.lock"]);
    assert_eq!(answer.projects[0].path, "packages/core");
}

#[test]
fn a_tasks_command_answers_listing_13_over_the_tables() {
    let request = json!({"v": 1, "ask": "tasks", "project": "packages/core"});
    let answer = r#"{"v":1,"tasks":{"test":{"run":["cargo test -p core"],
        "inputs":[".","^"],"outputs":[]}}}"#;
    let mut world = world_answering("ext/tasks", request, answer);
    let source = format!("{CMAKE}\n[commands]\ntasks = \"ext/tasks\"\n");
    let answer = tasks(&mut world, &local(&source), "packages/core")
        .unwrap()
        .unwrap();
    // The command replaces the table of the same name and adds nothing else.
    assert_eq!(
        commands(&answer),
        [
            (
                "build".to_owned(),
                vec![
                    "cmake -B build -S .".to_owned(),
                    "cmake --build build".to_owned()
                ]
            ),
            ("test".to_owned(), vec!["cargo test -p core".to_owned()]),
        ]
    );
}

/// The command receives the listing's request with `project`, the one key
/// urepo adds to it.
#[test]
fn an_inputs_command_answers_listing_13() {
    let request = json!({"v": 1, "ask": "inputs", "task": "core:test", "project": "core"});
    let answer = r#"{"v":1,"files":["Cargo.lock"],"values":{"features":"a,b"}}"#;
    let mut world = world_answering("ext/inputs", request, answer);
    let answer = inputs(&mut world, &local(COMMANDS), "core:test")
        .unwrap()
        .unwrap();
    assert_eq!(answer.files, ["Cargo.lock"]);
    assert_eq!(answer.values["features"], "a,b");
}

#[test]
fn an_instances_command_answers_listing_13() {
    let request = json!({"v": 1, "ask": "instances", "project": "portal", "environment": "prod"});
    let answer = r#"{"v":1,"instances":["demo","clinic-a","clinic-b"]}"#;
    let mut world = world_answering("ext/instances", request, answer);
    let extension = local(COMMANDS);
    let request = InstancesRequest {
        v: MessageVersion,
        project: "portal".parse().unwrap(),
        environment: "prod".parse().unwrap(),
    };
    let answer = world
        .run(async |sys| extension.instances(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    let names: Vec<&str> = answer
        .instances
        .iter()
        .map(|instance| instance.as_str())
        .collect();
    assert_eq!(names, ["demo", "clinic-a", "clinic-b"]);
}

#[test]
fn a_current_command_answers_listing_13() {
    let request = json!({
        "v": 1, "ask": "current", "project": "hub", "root": "/work", "path": "hub",
        "environment": "prod", "instance": ""
    });
    let mut world = world_answering("ext/current", request, r#"{"v":1,"commit":"5b02a91c77e0"}"#);
    let extension = local(COMMANDS);
    let request = CurrentRequest {
        v: MessageVersion,
        project: "hub".parse().unwrap(),
        root: ROOT.to_owned(),
        path: "hub".to_owned(),
        environment: "prod".parse().unwrap(),
        instance: None,
    };
    let answer = world
        .run(async |sys| extension.current(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(answer.commit.unwrap().as_str(), "5b02a91c77e0");
}

/// A release command runs in the checkout the request names, not in the
/// workspace the extension was loaded from.
#[test]
fn a_release_command_runs_in_the_request_root() {
    let mut world = world();
    world.process(|invocation| {
        (invocation.script() == Some("ext/current")).then(|| {
            if invocation.folder() == Path::new("/checkout") {
                Behaviour::exit(0).stdout(r#"{"v":1,"commit":null}"#)
            } else {
                Behaviour::exit(1).stderr(format!("ran in {}", invocation.folder().display()))
            }
        })
    });
    let extension = local(COMMANDS);
    let request = CurrentRequest {
        v: MessageVersion,
        project: "hub".parse().unwrap(),
        root: "/checkout".to_owned(),
        path: "hub".to_owned(),
        environment: "prod".parse().unwrap(),
        instance: None,
    };
    let answer = world
        .run(async |sys| extension.current(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(answer.commit, None);
}

#[test]
fn a_plan_command_answers_listing_13() {
    let request = json!({
        "v": 1, "ask": "plan", "project": "hub", "root": "/work", "path": "hub",
        "environment": "prod", "instance": "",
        "from": "5b02a91c77e0", "to": "7c1e0d4a9b1f"
    });
    let answer = r#"{"v":1,"steps":[{"on":"Hub Backend","do":"change","what":"image",
        "undo":"previous image"},{"on":"Hub Backend","do":"run","what":"2 migrations",
        "undo":"none"}]}"#;
    let mut world = world_answering("ext/plan", request, answer);
    let extension = local(COMMANDS);
    let request = PlanRequest {
        v: MessageVersion,
        project: "hub".parse().unwrap(),
        root: ROOT.to_owned(),
        path: "hub".to_owned(),
        environment: "prod".parse().unwrap(),
        instance: None,
        from: Some("5b02a91c77e0".parse().unwrap()),
        to: "7c1e0d4a9b1f".parse().unwrap(),
    };
    let answer = world
        .run(async |sys| extension.plan(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(answer.steps.len(), 2);
    assert_eq!(answer.steps[1].action, "run");
}

#[test]
fn an_apply_command_answers_listing_13() {
    let request = json!({
        "v": 1, "ask": "apply", "project": "hub", "root": "/work", "path": "hub",
        "environment": "prod", "instance": "",
        "commit": "7c1e0d4a9b1f", "images": {"api": "sha256:41d7..."}
    });
    let mut world = world_answering("ext/apply", request, r#"{"v":1,"ok":true}"#);
    let extension = local(COMMANDS);
    let request = ApplyRequest {
        v: MessageVersion,
        project: "hub".parse().unwrap(),
        root: ROOT.to_owned(),
        path: "hub".to_owned(),
        environment: "prod".parse().unwrap(),
        instance: None,
        commit: "7c1e0d4a9b1f".parse().unwrap(),
        images: [("api".parse().unwrap(), "sha256:41d7...".to_owned())].into(),
    };
    let answer = world
        .run(async |sys| extension.apply(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(answer.ok);
}

#[test]
fn a_command_that_exits_with_a_failure_reports_its_standard_error() {
    let mut world = world();
    world.process(|invocation| {
        (invocation.script() == Some("ext/discover")).then(|| {
            Behaviour::exit(2)
                .stdout("{}")
                .stderr("cmake is not installed\n")
        })
    });
    let error = discover(&mut world, &local(COMMANDS)).unwrap_err();
    assert_eq!(
        error,
        ExtensionError::Failed {
            extension: "cloud".parse().unwrap(),
            question: Question::Discover,
            reason: "cmake is not installed".to_owned(),
        }
    );
}

#[test]
fn a_command_that_does_not_exist_cannot_start() {
    let mut world = world();
    let error = discover(&mut world, &local(COMMANDS)).unwrap_err();
    assert!(
        matches!(error, ExtensionError::Unstartable { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("ext/discover"), "{error}");
}

/// A command the shell may not execute never ran: the extension file is
/// wrong, which exits 2, and the error says what to do.
#[test]
fn a_command_without_its_executable_bit_is_the_files_fault() {
    let mut world = world();
    world.process(|invocation| {
        (invocation.script() == Some("ext/discover"))
            .then(|| Behaviour::exit(126).stderr("sh: 1: ext/discover: Permission denied\n"))
    });
    let error = discover(&mut world, &local(COMMANDS)).unwrap_err();
    assert!(
        matches!(&error, ExtensionError::Unstartable { command, .. } if command == "ext/discover"),
        "{error}"
    );
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    let message = error.to_string();
    assert!(
        message.contains("`cloud`") && message.contains("`discover`"),
        "{message}"
    );
    assert!(message.contains("chmod +x"), "{message}");
}

/// A world where `ext/discover` prints `output` and succeeds.
fn world_printing(output: &'static str) -> World {
    let mut world = world();
    world.process(move |invocation| {
        (invocation.script() == Some("ext/discover")).then(|| Behaviour::exit(0).stdout(output))
    });
    world
}

#[test]
fn an_answer_that_is_not_json_is_malformed() {
    let mut world = world_printing("compiling...\n");
    let error = discover(&mut world, &local(COMMANDS)).unwrap_err();
    assert!(
        matches!(
            error,
            ExtensionError::Malformed {
                question: Question::Discover,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn an_answer_with_an_unknown_version_is_malformed() {
    let mut world = world_printing(r#"{"v":2,"read":[],"projects":[]}"#);
    let error = discover(&mut world, &local(COMMANDS)).unwrap_err();
    assert!(
        matches!(&error, ExtensionError::Malformed { .. }),
        "{error}"
    );
    assert!(
        error.to_string().contains("message version 2 is unknown"),
        "{error}"
    );
}

#[test]
fn an_answer_with_an_unknown_key_is_malformed() {
    let mut world = world_printing(r#"{"v":1,"read":[],"projects":[],"extra":1}"#);
    let error = discover(&mut world, &local(COMMANDS)).unwrap_err();
    assert!(matches!(error, ExtensionError::Malformed { .. }), "{error}");
}

/// The release questions run in the release job and see its credentials;
/// the stored answers see only what finds the tools.
#[test]
fn release_commands_see_every_variable_and_stored_answers_only_the_tools() {
    let mut world = world();
    world.set_variable("FLY_API_TOKEN", "secret");
    world.process(|invocation| {
        let answer = match invocation.script()? {
            "ext/inputs" => r#"{"v":1,"files":[],"values":{}}"#,
            "ext/current" => r#"{"v":1,"commit":null}"#,
            _ => return None,
        };
        Some(
            match invocation.variable("FLY_API_TOKEN") {
                Some(_) => Behaviour::exit(1).stderr("FLY_API_TOKEN is set"),
                None => Behaviour::exit(2).stderr("FLY_API_TOKEN is unset"),
            }
            .stdout(answer),
        )
    });
    let extension = local(COMMANDS);
    let inputs = inputs(&mut world, &extension, "core:test").unwrap_err();
    assert!(inputs.to_string().contains("is unset"), "{inputs}");
    let request = CurrentRequest {
        v: MessageVersion,
        project: "hub".parse().unwrap(),
        root: ROOT.to_owned(),
        path: "hub".to_owned(),
        environment: "prod".parse().unwrap(),
        instance: None,
    };
    let current = world
        .run(async |sys| extension.current(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(current.to_string().contains("is set"), "{current}");
}
