//! Extensions: the ones that ship with urepo, and the ones that the file
//! gives, joined into one [`Extensions`].
//!
//! This urepo runs no extension of the file and no extension that is a
//! program yet. A `[lang.<name>]` for a language that does not ship, or with
//! `detect`, is refused. The deploy extensions of `[deploy.<name>]` are
//! refused when a deploy uses them.

use std::path::Path;

use urepo_api::{Config, ExtensionError, Extensions, FILE};
use urepo_sys::Sys;

use crate::words;

/// The extensions of the repository at `root` with `config`: `shipped`,
/// with what the file adds. It reads nothing of `sys` and `root` yet.
///
/// # Errors
///
/// When the file gives a language that this urepo cannot load, and when
/// `[project.<name>.deploy]` sets a key that its deploy extension does not
/// read.
pub fn load(
    _sys: &dyn Sys,
    _root: &Path,
    config: &Config,
    shipped: Extensions,
) -> Result<Extensions, ExtensionError> {
    for (name, language) in &config.languages {
        let ships = shipped.languages.iter().any(|known| known.name() == name);
        if language.detect.is_some() || !ships {
            return Err(ExtensionError::not_built(format!("[lang.{name}]")));
        }
    }
    for (project, written) in &config.projects {
        let Some(deploy) = &written.deploy else {
            continue;
        };
        let Some(extension) = deploy
            .extension
            .as_deref()
            .and_then(|name| shipped.deploy(name))
        else {
            continue;
        };
        let read = extension.settings();
        let known: Vec<&str> = read.iter().map(String::as_str).collect();
        if let Some(key) = deploy
            .settings
            .keys()
            .find(|key| !known.contains(&key.as_str()))
        {
            let fix = match words::nearest_close(key, &known).first() {
                Some(nearest) => format!("write project.{project}.deploy.{nearest}"),
                None => "remove it".to_owned(),
            };
            return Err(ExtensionError::new(format!(
                "{FILE}: project.{project}.deploy.{key} is not a key of {FILE}\n  fix: {fix}"
            )));
        }
    }
    Ok(shipped)
}
