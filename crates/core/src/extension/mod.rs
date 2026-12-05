//! Extensions: the ones that ship with urepo, and the ones that the
//! repository gives, joined into one [`Extensions`].
//!
//! The repository gives a language in the file, as `[lang.<name>]` with
//! `detect`. It gives a language or a deploy as a program when `[tools]`
//! pins a program named `urepo-lang-<name>` or `urepo-deploy-<name>`. Such
//! a program is a pinned tool: [`PinnedPrograms`] installs it and gives its
//! path, and urepo never looks for it on `PATH`. urepo asks such a program
//! each question in JSON, and reads one answer.

mod file_language;
mod kept;
mod program;
mod program_deploy;
mod program_language;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_api::{Config, Deploy, ExtensionError, Extensions, FILE, Language};
use urepo_sys::{BoxFuture, Sys};

use crate::extension::file_language::FileLanguage;
use crate::extension::program::Program;
use crate::extension::program_deploy::ProgramDeploy;
use crate::extension::program_language::ProgramLanguage;
use crate::{hash, words};

/// The start of the name of a language program.
const LANG: &str = "urepo-lang-";

/// The start of the name of a deploy program.
const DEPLOY: &str = "urepo-deploy-";

/// How long urepo waits for the answer of a language program.
const LANGUAGE_LIMIT: Duration = Duration::from_secs(5 * 60);

/// How long urepo waits for the answer of a deploy program.
const DEPLOY_LIMIT: Duration = Duration::from_secs(60 * 60);

/// The pinned tools, as an extension program gets them.
pub trait PinnedPrograms: Send + Sync {
    /// The path of the program `name`, which `[tools]` pins: installed the
    /// first time, from its archive in the lock.
    fn program<'a>(
        &'a self,
        sys: &'a dyn Sys,
        name: &'a str,
    ) -> BoxFuture<'a, Result<PathBuf, ExtensionError>>;
}

/// The extensions of the repository at `root`, with `files` and `config`:
/// `shipped`, with what the repository adds. `pinned` gives the path of
/// each extension program.
///
/// # Errors
///
/// When the file gives a language that no extension can load, when a
/// program has the name of an extension that already exists, and when
/// `[project.<name>.deploy]` sets a key that its deploy extension does not
/// read.
pub fn load(
    sys: &dyn Sys,
    root: &Path,
    files: &[String],
    config: &Config,
    mut shipped: Extensions,
    pinned: &Arc<dyn PinnedPrograms>,
) -> Result<Extensions, ExtensionError> {
    add_programs(
        sys,
        root,
        files,
        config,
        pinned,
        &mut shipped.languages,
        &mut shipped.deploys,
    )?;
    add_file_languages(config, &mut shipped.languages)?;
    check_settings(config, &shipped)?;
    Ok(shipped)
}

/// Adds an extension for each program that `[tools]` pins with the name of
/// an extension.
fn add_programs(
    sys: &dyn Sys,
    root: &Path,
    files: &[String],
    config: &Config,
    pinned: &Arc<dyn PinnedPrograms>,
    languages: &mut Vec<Box<dyn Language>>,
    deploys: &mut Vec<Box<dyn Deploy>>,
) -> Result<(), ExtensionError> {
    let program = |name: &str, limit: Duration| Program {
        name: name.to_owned(),
        root: root.to_path_buf(),
        limit,
        pinned: Arc::clone(pinned),
    };
    for tool in &config.tools {
        if let Some(rest) = tool.name.strip_prefix(LANG) {
            let name = rest.split('-').next().unwrap_or_default();
            if name.is_empty() {
                return Err(unnamed(&tool.name, "urepo-lang-go"));
            }
            if let Some(known) = languages.iter().find(|known| known.name() == name) {
                return Err(taken(&tool.name, &format!("lang = \"{}\"", known.name())));
            }
            let kept_at = sys.home_folder().ok().map(|home| {
                home.join(".urepo/extensions")
                    .join(format!("{}.json", hash::json(&(root, &tool.name))))
            });
            languages.push(Box::new(ProgramLanguage {
                name: name.to_owned(),
                program: program(&tool.name, LANGUAGE_LIMIT),
                kept_at,
                files: hash::json(&files),
                kept: Mutex::new(None),
            }));
        } else if let Some(name) = tool.name.strip_prefix(DEPLOY) {
            if name.is_empty() {
                return Err(unnamed(&tool.name, "urepo-deploy-fly"));
            }
            if deploys.iter().any(|known| known.name() == name) || config.deploys.contains_key(name)
            {
                return Err(taken(&tool.name, &format!("deploy = \"{name}\"")));
            }
            deploys.push(Box::new(ProgramDeploy {
                name: name.to_owned(),
                program: program(&tool.name, DEPLOY_LIMIT),
            }));
        }
    }
    Ok(())
}

/// The error of the program `tool`, whose name names no extension.
fn unnamed(tool: &str, example: &str) -> ExtensionError {
    ExtensionError::new(format!(
        "{FILE}: tools.{tool} names no extension\n  fix: write the name of the extension after {tool}, such as {example}"
    ))
}

/// The error of the program `tool`, whose extension `written` already
/// names.
fn taken(tool: &str, written: &str) -> ExtensionError {
    ExtensionError::new(format!(
        "{FILE}: tools.{tool} gives {written}, and another extension gives it too\n  fix: remove tools.{tool}, or give it another name"
    ))
}

/// Adds a language for each `[lang.<name>]` with `detect`, and checks that
/// each other `[lang.<name>]` changes a language that exists.
fn add_file_languages(
    config: &Config,
    languages: &mut Vec<Box<dyn Language>>,
) -> Result<(), ExtensionError> {
    for (name, language) in &config.languages {
        let known = languages.iter().any(|known| known.name() == name);
        match (&language.detect, known) {
            (Some(_), true) => {
                return Err(ExtensionError::new(format!(
                    "{FILE}: lang.{name}.detect is set, and an extension already gives {name}\n  fix: remove lang.{name}.detect"
                )));
            }
            (Some(detect), false) => languages.push(Box::new(FileLanguage {
                name: name.clone(),
                detect: detect.clone(),
            })),
            (None, true) => {}
            (None, false) => {
                return Err(ExtensionError::new(format!(
                    "{FILE}: [lang.{name}] has no detect, and no extension gives {name}\n  fix: add detect to [lang.{name}], or pin urepo-lang-{name} in [tools]"
                )));
            }
        }
    }
    Ok(())
}

/// Checks that each key of each `[project.<name>.deploy]` is one that its
/// deploy extension reads.
fn check_settings(config: &Config, extensions: &Extensions) -> Result<(), ExtensionError> {
    for (project, written) in &config.projects {
        let Some(deploy) = &written.deploy else {
            continue;
        };
        let Some(extension) = deploy
            .extension
            .as_deref()
            .and_then(|name| extensions.deploy(name))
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
            let path = format!("project.{project}.deploy.{key}");
            let place = config
                .line(&path)
                .map_or_else(|| FILE.to_owned(), |line| format!("{FILE}:{line}"));
            return Err(ExtensionError::new(format!(
                "{place}: {path} is not a key of {FILE}\n  fix: {fix}"
            )));
        }
    }
    Ok(())
}
