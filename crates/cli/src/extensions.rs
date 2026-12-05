//! The extensions that ship with urepo.

use std::path::Path;

use urepo_api::Extensions;
use urepo_deploy_wrangler::Wrangler;
use urepo_forge_github::GitHub;
use urepo_lang_js_npm::Npm;
use urepo_lang_python_uv::Uv;

/// The extensions that ship with urepo, for the repository at `root`.
pub(crate) fn shipped(root: &Path) -> Extensions {
    Extensions {
        languages: vec![Box::new(Uv), Box::new(Npm)],
        deploys: vec![Box::new(Wrangler)],
        forge: Box::new(GitHub::new(root)),
        services: Vec::new(),
    }
}
