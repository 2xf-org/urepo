//! A runner of continuous integration: a world with GitHub's caller, a
//! simulated bucket, and the variables of a workflow run; and the scheduler
//! of the workspace it checked out.

use std::path::Path;
use std::sync::LazyLock;

use urepo_core::config::Configuration;
use urepo_core::extension::{Extension, ExtensionCatalog};
use urepo_core::model::ExtensionName;
use urepo_core::session::{Outside, Session};
use urepo_ext::Compose;
use urepo_sys::Sys;
use urepo_sys::sim::{Bucket, World};

use super::github;
use super::questions::ROOT;

/// Where the bucket is served.
pub(crate) const BASE: &str = "https://s3.test/bucket";

/// A runner of workflow run 100 whose jobs read the bucket with the key
/// `access_key_id` and write `prefix` of it, as `UREPO_STORE_WRITE` says.
pub(crate) fn runner(seed: u64, access_key_id: &str, prefix: &str) -> World {
    let mut world = World::new(seed);
    world.serve(
        BASE,
        Bucket::new(BASE)
            .allow_read(access_key_id, "")
            .allow_write(access_key_id, &format!("{prefix}/")),
    );
    github::caller(&mut world);
    for (name, value) in [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_RUN_ID", "100"),
        ("UREPO_STORE_WRITE", prefix),
        ("AWS_ENDPOINT_URL", "https://s3.test"),
        ("AWS_ACCESS_KEY_ID", access_key_id),
        ("AWS_SECRET_ACCESS_KEY", "SECRET"),
    ] {
        world.set_variable(name, value);
    }
    world
}

/// The program that runs stacks, which no test here starts.
static STACKS: LazyLock<Compose> = LazyLock::new(Compose::new);

fn no_built_in(_: &Path) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

fn no_available(_: &Configuration) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

/// A session of the workspace at the root with no extension.
pub(crate) fn session(sys: &dyn Sys) -> Session<'_> {
    session_with(sys, &[])
}

/// A session of the workspace at the root with no extension available, and
/// `built_in_names` as the names of the built-in ones.
pub(crate) fn session_with<'call>(
    sys: &'call dyn Sys,
    built_in_names: &'call [ExtensionName],
) -> Session<'call> {
    let catalog = ExtensionCatalog {
        built_in_names,
        built_in: &no_built_in,
        available: &no_available,
    };
    let outside = Outside { stacks: &*STACKS };
    Session::open(sys, Path::new(ROOT), catalog, outside)
}
