//! The tools that are installed on this machine, in `~/.urepo/tools`, one
//! folder for each version and archive.

use std::path::{Path, PathBuf};

use urepo_api::Config;
use urepo_sys::{Kind, OperatingSystem, Sys};

use crate::tool::archive::{self, Named};
use crate::tool::error::ToolError;
use crate::tool::known;
use crate::tool::lock::Locked;

/// How deep below its folder the programs of a `[tool.<name>]` are looked
/// for.
const DEEPEST: usize = 3;

/// The extensions of a program on Windows, in the order that they are tried.
const WINDOWS: [&str; 3] = [".exe", ".cmd", ".bat"];

/// The folder of the archive `locked` below `home`, `~/.urepo`.
#[must_use]
pub fn folder(home: &Path, locked: &Locked) -> PathBuf {
    home.join("tools").join(format!(
        "{}-{}-{}",
        locked.tool, locked.version, locked.sha256
    ))
}

/// Whether the archive `locked` is installed.
///
/// # Errors
///
/// When the machine refuses to look.
pub fn is_installed(sys: &dyn Sys, home: &Path, locked: &Locked) -> Result<bool, ToolError> {
    Ok(sys.metadata(&folder(home, locked))?.is_some())
}

/// Installs the archive `locked` when it is not installed yet, and returns
/// whether it was installed now.
///
/// # Errors
///
/// When the archive cannot be downloaded, does not match, or cannot be
/// unpacked.
pub async fn install(sys: &dyn Sys, home: &Path, locked: &Locked) -> Result<bool, ToolError> {
    if is_installed(sys, home, locked)? {
        return Ok(false);
    }
    let named = Named {
        tool: &locked.tool,
        version: &locked.version,
    };
    let target = folder(home, locked);
    sys.create_folder(target.parent().unwrap_or(home))?;
    archive::install(sys, named, &locked.url, &locked.sha256, &target).await?;
    Ok(true)
}

/// The folders of the installed archive `locked` that go on `PATH`, in
/// order.
///
/// # Errors
///
/// When `config` names no such tool, or the machine refuses to look.
pub fn bin(
    sys: &dyn Sys,
    config: &Config,
    home: &Path,
    locked: &Locked,
) -> Result<Vec<PathBuf>, ToolError> {
    let source = known::source(config, &locked.tool)?;
    let top = folder(home, locked);
    let archive = source.archive(&locked.version, locked.tag.as_deref(), sys.platform());
    if let Some(bin) = archive.and_then(|archive| archive.bin) {
        return Ok(bin.iter().map(|folder| top.join(folder)).collect());
    }
    let mut found = Vec::new();
    look(sys, &top, &source.programs, DEEPEST, &mut found)?;
    found.sort();
    Ok(found)
}

/// Adds `folder`, and each folder below it to `depth`, that holds a program
/// named in `programs`.
fn look(
    sys: &dyn Sys,
    folder: &Path,
    programs: &[String],
    depth: usize,
    found: &mut Vec<PathBuf>,
) -> Result<(), ToolError> {
    let entries = sys.list(folder)?;
    if programs
        .iter()
        .any(|program| program_in(sys, folder, program).is_some())
    {
        found.push(folder.to_path_buf());
    }
    if depth == 0 {
        return Ok(());
    }
    for entry in entries {
        if entry.kind == Kind::Folder {
            look(sys, &folder.join(&entry.name), programs, depth - 1, found)?;
        }
    }
    Ok(())
}

/// The program `name` in `folder`, with the extension of a program on
/// Windows, or `None`.
#[must_use]
pub fn program_in(sys: &dyn Sys, folder: &Path, name: &str) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = if sys.platform().operating_system == OperatingSystem::Windows {
        WINDOWS
            .iter()
            .map(|extension| folder.join(format!("{name}{extension}")))
            .collect()
    } else {
        vec![folder.join(name)]
    };
    candidates.into_iter().find(|path| {
        sys.metadata(path)
            .ok()
            .flatten()
            .is_some_and(|metadata| metadata.kind != Kind::Folder)
    })
}

/// The name of each program in `folders`, without its extension on Windows.
#[must_use]
pub fn programs_in(sys: &dyn Sys, folders: &[PathBuf]) -> Vec<String> {
    let windows = sys.platform().operating_system == OperatingSystem::Windows;
    let mut names = Vec::new();
    for folder in folders {
        for entry in sys.list(folder).unwrap_or_default() {
            if entry.kind == Kind::Folder {
                continue;
            }
            let name = if windows {
                let Some(stem) = WINDOWS
                    .iter()
                    .find_map(|extension| entry.name.strip_suffix(extension))
                else {
                    continue;
                };
                stem.to_owned()
            } else {
                entry.name.clone()
            };
            names.push(name);
        }
    }
    names
}
