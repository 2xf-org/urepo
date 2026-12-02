//! The helpers every caller runs a process with: the variables it sees, the
//! shell, how it ended, and what it wrote.

use std::collections::BTreeMap;
use std::path::PathBuf;

use urepo_sys::sim::{Behaviour, World};
use urepo_sys::{
    Architecture, Command, Exit, Input, OperatingSystem, Output, Platform, Stream, Variables,
};

const WINDOWS: Platform = Platform {
    operating_system: OperatingSystem::Windows,
    architecture: Architecture::X86_64,
};

/// A world whose caller sets `PATH`, `HOME`, `SYSTEMROOT` and a token.
fn world(platform: Option<Platform>) -> World {
    let mut world = World::new(3);
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("HOME", "/home/ann");
    world.set_variable("SYSTEMROOT", "C:\\Windows");
    world.set_variable("TOKEN", "secret");
    if let Some(platform) = platform {
        world.set_platform(platform);
    }
    world
}

/// The names of the variables each case gives a process.
fn names(platform: Option<Platform>) -> [Vec<String>; 3] {
    world(platform)
        .run(async |sys| {
            let names = |variables: Variables| -> Vec<String> {
                BTreeMap::from(variables).into_keys().collect()
            };
            [
                names(Variables::none(sys)),
                names(Variables::only(sys, &["PATH", "LANG"])),
                names(Variables::all(sys).with("LC_ALL", "C")),
            ]
        })
        .finished()
        .expect("the run is not killed")
}

#[test]
fn each_case_gives_a_process_only_what_it_names() {
    let [none, only, all] = names(None);
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(only, ["PATH"]);
    assert_eq!(all, ["HOME", "LC_ALL", "PATH", "SYSTEMROOT", "TOKEN"]);
}

#[test]
fn on_windows_every_process_gets_systemroot() {
    let [none, only, _] = names(Some(WINDOWS));
    assert_eq!(none, ["SYSTEMROOT"]);
    assert_eq!(only, ["PATH", "SYSTEMROOT"]);
}

#[test]
fn a_later_variable_replaces_an_earlier_one() {
    let variables = world(None)
        .run(async |sys| {
            Variables::none(sys)
                .with("HOME", "/given")
                .with_caller(sys, &["HOME", "UNSET"])
        })
        .finished()
        .expect("the run is not killed");
    let variables = BTreeMap::from(variables);
    assert_eq!(
        variables,
        BTreeMap::from([("HOME".to_owned(), "/home/ann".to_owned())])
    );
}

#[test]
fn the_shell_runs_a_script_in_a_folder_with_nothing_else() {
    let command = Command::shell("cargo test", PathBuf::from("/work"));
    assert_eq!(command.program, "sh");
    assert_eq!(command.arguments, ["-c", "cargo test"]);
    assert_eq!(command.folder, PathBuf::from("/work"));
    assert!(command.variables.is_empty());
    assert_eq!(command.input, Input::Closed);
    assert_eq!(command.output, Output::Captured);
}

#[test]
fn a_quoted_word_survives_the_shell() {
    assert_eq!(Command::quote("-k"), "'-k'");
    assert_eq!(Command::quote("it's"), r"'it'\''s'");
    assert_eq!(Command::quote(""), "''");
}

#[test]
fn an_ending_reads_as_a_phrase() {
    assert_eq!(Exit { status: Some(3) }.to_string(), "exited with status 3");
    assert_eq!(Exit { status: None }.to_string(), "was ended by a signal");
}

#[test]
fn a_finished_process_keeps_its_streams_apart_and_in_order() {
    let mut world = World::new(8);
    world.process(|_| {
        Some(
            Behaviour::exit(2)
                .stdout("one\n")
                .stderr("two\n")
                .stdout("three\n"),
        )
    });
    let mut seen = Vec::new();
    let finished = world
        .run(async |sys| {
            let mut child = sys
                .spawn(Command::shell("build", PathBuf::from("/work")))
                .expect("the shell starts");
            let finished = child.finish().await.expect("the shell ends");
            let mut child = sys
                .spawn(Command::shell("build", PathBuf::from("/work")))
                .expect("the shell starts");
            let exit = child
                .follow(|chunk| seen.push(chunk.stream))
                .await
                .expect("the shell ends");
            assert_eq!(exit, finished.exit);
            finished
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(finished.exit, Exit { status: Some(2) });
    assert_eq!(finished.stdout(), b"one\nthree\n");
    assert_eq!(finished.stderr(), b"two\n");
    assert_eq!(finished.interleaved(), b"one\ntwo\nthree\n");
    assert_eq!(seen, [Stream::Out, Stream::Error, Stream::Out]);
}

#[test]
fn a_path_joins_by_the_platforms_separator() {
    let folders = [PathBuf::from("/a"), PathBuf::from("/b")];
    assert_eq!(OperatingSystem::Linux.join_paths(&folders), "/a:/b");
    assert_eq!(OperatingSystem::Windows.join_paths(&folders), "/a;/b");
    assert_eq!(OperatingSystem::Macos.join_paths(&[]), "");
}
