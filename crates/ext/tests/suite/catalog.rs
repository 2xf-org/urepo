//! Which extensions a workspace has: the five built-in names, and one local
//! extension per extension file.

use std::path::Path;

use urepo_core::Error;
use urepo_core::config::{ConfigError, Configuration};
use urepo_core::extension::Extension;
use urepo_ext::{available, built_in_names};
use urepo_sys::sim::World;

const ROOT_FILE: &str = "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\n";

/// A workspace at `/work` with a local extension `cmake`.
fn configuration() -> Configuration {
    let mut world = World::new(1);
    world
        .files_mut()
        .write("/work/.urepo/urepo.toml", ROOT_FILE);
    world.files_mut().write(
        "/work/.urepo/extensions/cmake.toml",
        "[extension]\nname = \"cmake\"\nschema = 1\n",
    );
    world
        .run(async |sys| Configuration::load(sys, Path::new("/work"), &built_in_names()))
        .finished()
        .expect("the run is not killed")
        .expect("the workspace is valid")
}

fn names(extensions: &[Box<dyn Extension>]) -> Vec<&str> {
    extensions
        .iter()
        .map(|extension| extension.name().as_str())
        .collect()
}

#[test]
fn the_five_built_in_names_are_reserved() {
    let reserved: Vec<String> = built_in_names().iter().map(ToString::to_string).collect();
    assert_eq!(reserved, ["cargo", "uv", "js", "docker", "pulumi"]);
}

#[test]
fn a_local_extension_may_not_take_a_reserved_name() {
    for reserved in ["cargo", "uv", "js", "docker", "pulumi"] {
        let mut world = World::new(1);
        world
            .files_mut()
            .write("/work/.urepo/urepo.toml", ROOT_FILE);
        world.files_mut().write(
            format!("/work/.urepo/extensions/{reserved}.toml"),
            format!("[extension]\nname = \"{reserved}\"\nschema = 1\n"),
        );
        let loaded = world
            .run(async |sys| Configuration::load(sys, Path::new("/work"), &built_in_names()))
            .finished()
            .unwrap();
        assert!(
            matches!(loaded, Err(Error::Config(ConfigError::Problems { .. }))),
            "{reserved}"
        );
    }
}

#[test]
fn the_extensions_are_the_built_in_ones_then_the_local_ones() {
    let configuration = configuration();
    assert_eq!(
        names(&available(&configuration)),
        ["cargo", "uv", "js", "docker", "pulumi", "cmake"]
    );
}

#[test]
fn a_skipped_extension_is_not_a_built_in_or_local_one_is_a_problem() {
    let mut world = World::new(1);
    world.files_mut().write(
        "/work/.urepo/urepo.toml",
        format!("{ROOT_FILE}skip = [\"uv\", \"nothing\"]\n"),
    );
    let loaded = world
        .run(async |sys| Configuration::load(sys, Path::new("/work"), &built_in_names()))
        .finished()
        .unwrap();
    let Err(Error::Config(error)) = loaded else {
        panic!("`nothing` is no extension: {loaded:?}");
    };
    assert!(
        error.to_string().contains("`nothing` is neither built in"),
        "{error}"
    );
}
