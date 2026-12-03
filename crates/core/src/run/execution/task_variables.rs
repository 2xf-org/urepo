//! The variables a task's process sees.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use urepo_sys::{Kind, OperatingSystem, Sys, Variables};

use crate::error::Error;
use crate::model::{Project, Task, VariableName, Workspace};
use crate::tool::Toolbox;

/// The caller's variables every task gets, after `PATH`.
const COPIED: [&str; 6] = [
    "HOME",
    "TMPDIR",
    "LANG",
    "TERM",
    "CARGO_HOME",
    "RUSTUP_HOME",
];

/// Additional operating-system variables a task needs on Windows.
const WINDOWS_COPIED: [&str; 4] = ["USERPROFILE", "TEMP", "TMP", "PATHEXT"];

/// What urepo gives a task beside its declared variables.
pub(crate) struct Defined<'call> {
    /// How many processors the scheduler granted, for `UREPO_CPUS`.
    pub(crate) cpus: usize,
    /// The `UREPO_PORT_` variables of the worktree's stacks.
    pub(crate) ports: &'call BTreeMap<VariableName, String>,
}

/// The variables of `task` in `project`, added in precedence order to
/// [`Variables::none`], with later entries replacing earlier ones of the same
/// name:
///
/// 1. `PATH`: the project's tools, then [`system_path`].
/// 2. `HOME`, `TMPDIR`, `LANG`, `TERM`, `CARGO_HOME`, and `RUSTUP_HOME` (plus
///    `USERPROFILE`, `TEMP`, `TMP`, and `PATHEXT` on Windows), copied from the
///    caller.
/// 3. `UREPO_CPUS`, `UREPO_ROOT` (the workspace root), and the worktree's
///    `UREPO_PORT_` variables.
/// 4. The `[env]` table of the workspace, then of the project.
/// 5. The variables named in `pass`, `secrets` and `ambient`, copied from the
///    caller.
///
/// A variable the caller does not set is left out.
///
/// # Errors
///
/// When a tool of the project is not installed.
pub(crate) fn variables(
    sys: &dyn Sys,
    toolbox: &Toolbox,
    workspace: &Workspace,
    project: &Project,
    task: &Task,
    defined: &Defined<'_>,
) -> Result<BTreeMap<String, String>, Error> {
    let operating_system = toolbox.platform().operating_system;
    let mut folders = toolbox.search_path(sys, project)?;
    folders.extend(system_path(sys, operating_system));
    let mut variables = Variables::none(sys)
        .with("PATH", operating_system.join_paths(&folders))
        .with_caller(sys, &COPIED);
    if operating_system == OperatingSystem::Windows {
        variables = variables.with_caller(sys, &WINDOWS_COPIED);
    }
    variables = variables
        .with("UREPO_CPUS", defined.cpus.to_string())
        .with("UREPO_ROOT", workspace.folder.to_string_lossy());
    for (name, value) in defined.ports {
        variables = variables.with(name.as_str(), value.clone());
    }
    for (name, value) in workspace.variables_of(project) {
        variables = variables.with(name.as_str(), value);
    }
    let passed: Vec<&str> = task
        .pass
        .iter()
        .chain(&task.secrets)
        .chain(&task.ambient)
        .map(VariableName::as_str)
        .collect();
    let variables = variables.with_caller(sys, &passed);
    Ok(variables.into())
}

/// The folders of `PATH` after the project's tools: the folder where rustup
/// puts `cargo`, then the system's own folders.
///
/// The list is fixed per operating system, so that a task finds `sh`, `git`
/// and `cargo` on every machine and never what one person's `PATH` adds:
/// `$CARGO_HOME/bin` (or `$HOME/.cargo/bin` when `CARGO_HOME` is unset), the
/// folder that supplies `cargo` on the caller's `PATH` when that folder has
/// none (rustup installed by a package manager), then
/// `/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin` (on Windows,
/// `%CARGO_HOME%\bin` or `%USERPROFILE%\.cargo\bin`, the folders supplying
/// `sh.exe` and `git.exe` from the caller's `PATH`, then `System32` and the
/// system root). `PATH`, `CARGO_HOME`, and `RUSTUP_HOME` are excluded from the
/// task key, so machines with different install paths share keys and records.
/// Pin what a task's result depends on as a tool, or run it in an image;
/// rustup's toolchain is named by `rust-toolchain.toml`, which the cargo
/// extension adds to the inputs.
pub fn system_path(sys: &dyn Sys, operating_system: OperatingSystem) -> Vec<PathBuf> {
    let cargo_bin = sys.variable("CARGO_HOME").map_or_else(
        || {
            let home_var = match operating_system {
                OperatingSystem::Linux | OperatingSystem::Macos => "HOME",
                OperatingSystem::Windows => "USERPROFILE",
            };
            sys.variable(home_var)
                .map(|home| PathBuf::from(home).join(".cargo").join("bin"))
        },
        |cargo_home| Some(PathBuf::from(cargo_home).join("bin")),
    );
    let mut folders: Vec<PathBuf> = cargo_bin.into_iter().collect();
    if let Some(folder) = caller_cargo_folder(sys, operating_system, folders.first()) {
        folders.push(folder);
    }
    match operating_system {
        OperatingSystem::Linux | OperatingSystem::Macos => {
            folders.extend(
                ["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from),
            );
        }
        OperatingSystem::Windows => {
            folders.extend(windows_shell_folders(sys));
            if let Some(root) = sys.variable("SYSTEMROOT") {
                folders.push(PathBuf::from(&root).join("System32"));
                folders.push(PathBuf::from(root));
            }
        }
    }
    folders
}

/// The folder of the caller's `PATH` that supplies `cargo`, when `default`,
/// rustup's own folder, has none: a rustup or a toolchain that a package
/// manager installed elsewhere.
fn caller_cargo_folder(
    sys: &dyn Sys,
    operating_system: OperatingSystem,
    default: Option<&PathBuf>,
) -> Option<PathBuf> {
    let (program, separator) = match operating_system {
        OperatingSystem::Linux | OperatingSystem::Macos => ("cargo", ':'),
        OperatingSystem::Windows => ("cargo.exe", ';'),
    };
    let has = |folder: &Path| {
        sys.metadata(&folder.join(program))
            .ok()
            .flatten()
            .is_some_and(|metadata| metadata.kind != Kind::Folder)
    };
    if default.is_some_and(|folder| has(folder)) {
        return None;
    }
    sys.variable("PATH")?
        .split(separator)
        .map(|entry| entry.trim().trim_matches('"'))
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .find(|folder| has(folder))
}

/// Folders on the caller's Windows `PATH` that supply `sh.exe` (and its sibling
/// `usr/bin` coreutils in a Git for Windows install) and `git.exe`, ordered
/// ahead of `System32` so POSIX utilities precede Windows built-ins.
fn windows_shell_folders(sys: &dyn Sys) -> Vec<PathBuf> {
    let Some(path) = sys.variable("PATH") else {
        return Vec::new();
    };
    let entries: Vec<PathBuf> = path
        .split(';')
        .map(|entry| entry.trim().trim_matches('"'))
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect();
    let has = |folder: &Path, program: &str| {
        sys.metadata(&folder.join(program))
            .ok()
            .flatten()
            .is_some_and(|metadata| metadata.kind != Kind::Folder)
    };
    let mut folders = Vec::new();
    let mut push_unique = |folder: PathBuf| {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    };
    if let Some(shell_folder) = entries.iter().find(|folder| has(folder, "sh.exe")) {
        if let Some(parent) = shell_folder.parent() {
            let usr_bin = parent.join("usr").join("bin");
            if has(&usr_bin, "sh.exe") {
                push_unique(usr_bin);
            }
        }
        push_unique(shell_folder.clone());
    }
    if let Some(git_folder) = entries.iter().find(|folder| has(folder, "git.exe")) {
        push_unique(git_folder.clone());
    }
    folders
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_sys::OperatingSystem;
    use urepo_sys::sim::World;

    use super::*;

    /// Checks that a `cargo` outside rustup's own folder, such as one a
    /// package manager installed, reaches tasks from the caller's `PATH`.
    #[test]
    fn a_cargo_outside_rustups_folder_comes_from_the_callers_path() {
        let mut world = World::new(0);
        world.set_variable("HOME", "/home/ann");
        world.set_variable("PATH", "/opt/tools/bin:/opt/homebrew/bin:/usr/bin");
        world
            .files_mut()
            .write("/opt/homebrew/bin/cargo", "#!/bin/sh\n");
        let folders = world
            .run(async |sys| system_path(sys, OperatingSystem::Macos))
            .finished()
            .expect("the run is not killed");
        assert_eq!(folders[0], PathBuf::from("/home/ann/.cargo/bin"));
        assert_eq!(folders[1], PathBuf::from("/opt/homebrew/bin"));
    }

    /// Checks that rustup's own folder wins when it has `cargo`, so the
    /// caller's `PATH` adds nothing.
    #[test]
    fn rustups_folder_with_cargo_takes_nothing_from_the_callers_path() {
        let mut world = World::new(0);
        world.set_variable("HOME", "/home/ann");
        world.set_variable("PATH", "/opt/homebrew/bin:/usr/bin");
        world
            .files_mut()
            .write("/home/ann/.cargo/bin/cargo", "#!/bin/sh\n");
        world
            .files_mut()
            .write("/opt/homebrew/bin/cargo", "#!/bin/sh\n");
        let folders = world
            .run(async |sys| system_path(sys, OperatingSystem::Linux))
            .finished()
            .expect("the run is not killed");
        assert_eq!(folders[1], PathBuf::from("/usr/local/bin"));
    }

    /// The list the documentation of [`system_path`] states, which no key
    /// holds.
    #[test]
    fn the_fixed_path_is_rustups_folder_then_the_systems() {
        let mut world = World::new(0);
        world.set_variable("HOME", "/home/ann");
        let folders = world
            .run(async |sys| system_path(sys, OperatingSystem::Linux))
            .finished()
            .expect("the run is not killed");
        let expected: Vec<PathBuf> = [
            "/home/ann/.cargo/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
        .map(PathBuf::from)
        .to_vec();
        assert_eq!(folders, expected);
    }

    #[test]
    fn cargo_home_overrides_the_default_cargo_bin_folder() {
        let mut world = World::new(0);
        world.set_variable("HOME", "/home/ann");
        world.set_variable("CARGO_HOME", "/opt/cargo");
        let folders = world
            .run(async |sys| system_path(sys, OperatingSystem::Linux))
            .finished()
            .expect("the run is not killed");
        assert_eq!(folders[0], PathBuf::from("/opt/cargo/bin"));
    }

    #[test]
    fn on_windows_the_shell_and_git_folders_precede_system32() {
        let mut world = World::new(0);
        world.set_variable("USERPROFILE", "/users/ann");
        world.set_variable("SYSTEMROOT", "/windows");
        world.set_variable("PATH", "/extra;/git/bin;/git/cmd");
        world.files_mut().write("/git/bin/sh.exe", "");
        world.files_mut().write("/git/usr/bin/sh.exe", "");
        world.files_mut().write("/git/cmd/git.exe", "");
        let folders = world
            .run(async |sys| system_path(sys, OperatingSystem::Windows))
            .finished()
            .expect("the run is not killed");
        let expected: Vec<PathBuf> = [
            "/users/ann/.cargo/bin",
            "/git/usr/bin",
            "/git/bin",
            "/git/cmd",
            "/windows/System32",
            "/windows",
        ]
        .map(PathBuf::from)
        .to_vec();
        assert_eq!(folders, expected);
    }
}
