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
/// `access_key_id` and write `prefix` of it: `trusted` for a push to `main`,
/// and `pr/<number>` for that pull request from a branch of `acme/shop`.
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
        ("AWS_ENDPOINT_URL", "https://s3.test"),
        ("AWS_ACCESS_KEY_ID", access_key_id),
        ("AWS_SECRET_ACCESS_KEY", "SECRET"),
    ] {
        world.set_variable(name, value);
    }
    match prefix.strip_prefix("pr/") {
        None => {
            world.set_variable("GITHUB_EVENT_NAME", "push");
            world.set_variable("GITHUB_REF", "refs/heads/main");
        }
        Some(number) => {
            world.set_variable("GITHUB_EVENT_NAME", "pull_request");
            world.set_variable("GITHUB_REF", format!("refs/pull/{number}/merge"));
            world.set_variable("GITHUB_EVENT_PATH", EVENT);
            let event = format!(
                r#"{{"pull_request":{{"number":{number},"head":{{"repo":{{"full_name":"acme/shop"}}}}}}}}"#
            );
            world.files_mut().write(EVENT, event);
        }
    }
    world
}

/// The event file of a pull request's run.
const EVENT: &str = "/runner/event.json";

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
