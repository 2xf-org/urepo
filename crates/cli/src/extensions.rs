//! The extensions that ship with urepo.

use std::path::Path;

use urepo_api::Extensions;
use urepo_core::config::Known;
use urepo_deploy_pulumi::Pulumi;
use urepo_deploy_railway::Railway;
use urepo_deploy_wrangler::Wrangler;
use urepo_forge_github::GitHub;
use urepo_lang_js_npm::Npm;
use urepo_lang_python_uv::Uv;
use urepo_lang_rust_cargo::Cargo;
use urepo_services_compose::Compose;

/// The tools that urepo knows where to get, as `[tools]` names them.
pub(crate) const TOOLS: [&str; 8] = [
    "python",
    "node",
    "uv",
    "pnpm",
    "bun",
    "pulumi",
    "railway",
    "cargo-nextest",
];

/// The names that the file of the repository at `root` can use: those of
/// the extensions that ship, and of [`TOOLS`].
pub(crate) fn known(root: &Path) -> Known {
    Known::new(&shipped(root), &TOOLS)
}

/// The extensions that ship with urepo, for the repository at `root`.
pub(crate) fn shipped(root: &Path) -> Extensions {
    Extensions {
        languages: vec![Box::new(Cargo), Box::new(Uv), Box::new(Npm)],
        deploys: vec![Box::new(Railway), Box::new(Wrangler), Box::new(Pulumi)],
        forge: Box::new(GitHub::new(root)),
        services: Box::new(Compose),
    }
}
