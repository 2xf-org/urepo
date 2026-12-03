//! A workspace in a simulated world and the call that checks.

use urepo_core::check;
use urepo_core::check::{
    Check, CheckName, CheckStatus, ConfigCheckRequest, ConfigCheckView, ProjectChecks,
    ProjectFindings,
};
use urepo_core::config::LockFile;
use urepo_core::extension::ExtensionError;
use urepo_core::model::Project;
use urepo_core::tool::Catalog;
use urepo_sys::Sys;
use urepo_sys::sim::World;

use super::session;
use super::world::{self, ROOT};

/// The running `urepo`, which is the version the root file pins.
pub(crate) const VERSION: &str = "0.1.0";

pub(crate) const ROOT_FILE: &str = r#"[workspace]
name    = "shop"
urepo = "0.1.0"

[tools]
uv = "0.6.0"
"#;

pub(crate) const PROJECT_FILE: &str = r#"[project]
name = "hub"

[task.build]
run = "build hub"
"#;

/// A lock file that matches the workspace on Linux on x86-64: `urepo` and
/// `uv 0.6.0`.
pub(crate) fn lock_file() -> LockFile {
    let platform = "linux-x86_64"
        .parse::<urepo_sys::Platform>()
        .expect("a platform");
    let source = Catalog::bundled()
        .source(
            &"uv".parse().expect("a tool"),
            &"0.6.0".parse().expect("a version"),
            platform,
        )
        .expect("the catalog knows uv");
    let hash = format!("sha256:{}", "a".repeat(64));
    let text = format!(
        "v = 1\n\n[urepo]\nversion = \"{VERSION}\"\n\n[urepo.checksums]\nlinux-x86_64 = \"{hash}\"\n\n\
         [tools.uv.\"0.6.0\".linux-x86_64]\nurl = \"{}\"\nhash = \"{hash}\"\n",
        source.url
    );
    LockFile::parse(&text).expect("the lock file reads")
}

/// A world with the workspace of the tests, a laptop's variables and the
/// lock that matches it.
pub(crate) fn world() -> World {
    let mut world = World::new(5);
    let lock = lock_file().to_toml();
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", ROOT_FILE),
            ("hub/urepo.toml", PROJECT_FILE),
            (".urepo/urepo.lock", &lock),
        ],
    );
    world.set_current_folder(ROOT);
    world
}

/// Images that every project has no problem with.
pub(crate) struct NoImageProblems;

impl ProjectChecks for NoImageProblems {
    fn check(&self, _sys: &dyn Sys, _project: &Project) -> Result<ProjectFindings, ExtensionError> {
        Ok(ProjectFindings::default())
    }
}

/// Runs `urepo config check` in `world`, as the version `running`.
pub(crate) fn check(world: &mut World, running: &str) -> ConfigCheckView {
    let running = running.parse().expect("a version");
    world
        .run(async |sys| {
            let request = ConfigCheckRequest {
                running: &running,
                images: &NoImageProblems,
            };
            check::workspace(&session::empty(sys), &request).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the workspace reads")
}

/// The check `name` of `view`.
pub(crate) fn find(view: &ConfigCheckView, name: CheckName) -> &Check {
    view.checks
        .iter()
        .find(|check| check.name == name)
        .unwrap_or_else(|| panic!("the view has no check {name:?}: {:#?}", view.checks))
}

/// The status of the check `name`.
pub(crate) fn status(view: &ConfigCheckView, name: CheckName) -> CheckStatus {
    find(view, name).status
}
