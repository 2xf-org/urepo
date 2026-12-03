//! The local extension, built from extension files: Listing 9.

use std::path::Path;

use urepo_core::config::ExtensionFile;
use urepo_core::extension::Extension;
use urepo_ext::Local;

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

fn local(source: &str) -> Local {
    let file = ExtensionFile::parse(source).expect("the extension file is valid");
    Local::new(file, Path::new(ROOT))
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
fn inputs_are_not_answered() {
    let mut world = world();
    let extension = local(CMAKE);
    assert_eq!(
        inputs(&mut world, &extension, "libs/a:build").unwrap(),
        None
    );
}

#[test]
fn a_file_without_detection_or_tasks_finds_nothing() {
    let mut world = world();
    let extension = local("[extension]\nname   = \"cloud\"\nschema = 1\n");
    assert_eq!(discover(&mut world, &extension).unwrap(), None);
    assert_eq!(tasks(&mut world, &extension, "hub").unwrap(), None);
}
