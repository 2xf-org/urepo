//! The extensions that ship with urepo.

use std::path::Path;

use urepo_api::{Extensions, Project};
use urepo_core::config::Known;
use urepo_core::tool;
use urepo_deploy_pulumi::Pulumi;
use urepo_deploy_railway::Railway;
use urepo_deploy_wrangler::Wrangler;
use urepo_forge_github::GitHub;
use urepo_lang_js_npm::Npm;
use urepo_lang_python_uv::Uv;
use urepo_lang_rust_cargo::Cargo;
use urepo_services_compose::Compose;

/// The names that the file of the repository at `root` can use: those of
/// the extensions that ship, and of the tools that urepo knows.
pub(crate) fn known(root: &Path) -> Known {
    known_to(&shipped(root))
}

/// The names that a file can use with the extensions `shipped`: theirs,
/// and those of the tools that urepo knows.
pub(crate) fn known_to(shipped: &Extensions) -> Known {
    Known::new(shipped, &tool::known::names())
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

/// `projects`, with the secrets that each deploy extension names added to
/// the secrets of each project that it deploys, as the workflows of the
/// forge pass them on.
pub(crate) fn with_deploy_secrets(projects: &[Project], extensions: &Extensions) -> Vec<Project> {
    let mut projects = projects.to_vec();
    for deploy in projects
        .iter_mut()
        .filter_map(|project| project.deploy.as_mut())
    {
        if let Some(extension) = deploy
            .extension
            .as_deref()
            .and_then(|name| extensions.deploy(name))
        {
            deploy.commands.secrets.extend(extension.secrets());
        }
    }
    projects
}
