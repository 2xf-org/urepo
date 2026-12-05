//! A simulated world with a workspace at [`ROOT`]: writing its files, and
//! running a program in it to the end.

use std::path::Path;

use urepo_old_core::Error;
use urepo_sys::Sys;
use urepo_sys::sim::{Outcome, World};

/// The workspace root of every fixture.
pub(crate) const ROOT: &str = "/work";

/// Writes `files`, relative to the root.
pub(crate) fn write(world: &mut World, files: &[(&str, &str)]) {
    for (path, text) in files {
        world.files_mut().write(Path::new(ROOT).join(path), *text);
    }
}

/// Runs `program` to the end in a world that holds each `(path, text)` of
/// `files`, with absolute paths.
pub(crate) fn in_world<T>(files: &[(&str, &str)], program: impl AsyncFnOnce(&dyn Sys) -> T) -> T {
    let mut world = World::new(0);
    for (path, text) in files {
        world.files_mut().write(path, *text);
    }
    world
        .run(program)
        .finished()
        .expect("a world without faults kills nothing")
}

/// The value of a finished call that did not fail.
pub(crate) fn finished<T>(outcome: Outcome<Result<T, Error>>) -> T {
    match outcome {
        Outcome::Finished(Ok(value)) => value,
        Outcome::Finished(Err(error)) => panic!("the call failed: {error}"),
        Outcome::Killed => panic!("the call was killed"),
    }
}
