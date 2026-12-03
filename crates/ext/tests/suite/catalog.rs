//! Which extensions a workspace has: the seven built-in names, and one local
//! extension per extension file.

use std::path::Path;

use urepo_core::Error;
use urepo_core::config::{ConfigError, Configuration};
use urepo_core::extension::{Extension, ExtensionError, Registry};
use urepo_core::model::ExtensionName;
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

fn name(text: &str) -> ExtensionName {
    text.parse().expect("the test names a valid extension")
}

#[test]
fn all_seven_built_in_names_are_reserved() {
    let reserved: Vec<String> = built_in_names().iter().map(ToString::to_string).collect();
    assert_eq!(
        reserved,
        ["cargo", "uv", "js", "docker", "compose", "github", "pulumi"]
    );
}

#[test]
fn a_local_extension_may_not_take_a_reserved_name() {
    for reserved in ["cargo", "uv", "js", "docker", "compose", "github", "pulumi"] {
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
fn the_available_extensions_are_the_implemented_built_in_ones_then_the_local_ones() {
    let configuration = configuration();
    assert_eq!(
        names(&available(&configuration)),
        [
            "cargo", "uv", "js", "docker", "compose", "github", "pulumi", "cmake"
        ]
    );
}

#[test]
fn the_registry_takes_the_enabled_extensions_from_them_in_order() {
    let configuration = configuration();
    let registry =
        Registry::new(&[name("cmake"), name("cargo")], available(&configuration)).unwrap();
    assert_eq!(format!("{registry:?}"), r#"["cmake", "cargo"]"#);
}

#[test]
fn every_built_in_name_has_an_implementation_that_can_be_enabled() {
    let configuration = configuration();
    let enabled: Vec<ExtensionName> = built_in_names();
    let registry = Registry::new(&enabled, available(&configuration)).unwrap();
    assert_eq!(
        format!("{registry:?}"),
        r#"["cargo", "uv", "js", "docker", "compose", "github", "pulumi"]"#
    );
}

#[test]
fn a_name_that_no_extension_has_is_unavailable() {
    let configuration = configuration();
    let error = Registry::new(&[name("nothing")], available(&configuration)).unwrap_err();
    assert_eq!(
        error,
        Error::Extension(ExtensionError::Unavailable {
            name: name("nothing")
        })
    );
}
