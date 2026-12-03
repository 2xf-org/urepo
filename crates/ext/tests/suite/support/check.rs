//! A workspace whose checks pass, and the call that checks.

use std::path::Path;

use urepo_core::check;
use urepo_core::check::{Check, CheckName, ConfigCheckRequest, ConfigCheckView};
use urepo_core::config::LockFile;
use urepo_core::tool::Catalog;
use urepo_ext::Docker;
use urepo_sys::sim::World;

use super::ci;
use super::questions::ROOT;

pub(crate) const VERSION: &str = "0.1.0";

const ROOT_FILE: &str = r#"[workspace]
name    = "shop"
urepo = "0.1.0"

[tools]
uv = "0.6.0"
"#;

const PROJECT_FILE: &str = r#"[project]
name = "hub"

[task.build]
run = "build hub"
"#;

fn lock() -> String {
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
    LockFile::parse(&text)
        .expect("the lock file reads")
        .to_toml()
}

/// A laptop with the workspace.
pub(crate) fn world() -> World {
    let mut world = World::new(21);
    let files = world.files_mut();
    files.write(format!("{ROOT}/.urepo/urepo.toml"), ROOT_FILE);
    files.write(format!("{ROOT}/hub/urepo.toml"), PROJECT_FILE);
    files.write(format!("{ROOT}/.urepo/urepo.lock"), lock());
    files.write(format!("{ROOT}/.gitignore"), "**/.urepo/local/\n");
    world.set_current_folder(ROOT);
    world
}

/// Runs `urepo config check` in `world`.
pub(crate) fn check(world: &mut World) -> ConfigCheckView {
    let running = VERSION.parse().expect("a version");
    let root = Path::new(ROOT);
    let docker = Docker::new(root, None);
    let names = urepo_ext::built_in_names();
    world
        .run(async |sys| {
            let request = ConfigCheckRequest {
                running: &running,
                images: &docker,
            };
            check::workspace(&ci::session_with(sys, &names), &request).await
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
        .unwrap_or_else(|| panic!("the view has no check {name:?}"))
}
