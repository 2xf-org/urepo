//! The view of `urepo tool shell`: the lines that put a project's tools on
//! the path of the current shell, so that an editor and a language server see
//! the versions that tasks see.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;
use urepo_sys::{Command, OperatingSystem, Platform, Sys};

use crate::error::{Error, Exits};
use crate::model::{Project, ToolName, Version};
use crate::tool::toolbox::Toolbox;

/// A shell whose syntax the lines are written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shell {
    /// `sh`, `bash` and `zsh`: `export PATH=...`.
    Posix,
    /// `fish`: `set -gx PATH ...`.
    Fish,
    /// PowerShell: `$env:PATH = ...`.
    PowerShell,
}

impl Shell {
    /// The shell to assume on `platform` when the person names none: PowerShell
    /// on Windows and a POSIX shell elsewhere.
    #[must_use]
    pub const fn default_for(platform: Platform) -> Self {
        match platform.operating_system {
            OperatingSystem::Windows => Self::PowerShell,
            OperatingSystem::Linux | OperatingSystem::Macos => Self::Posix,
        }
    }
}

/// The lines that put the tools of one project on the path of a shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolShellView {
    /// The version of this view, 1.
    pub v: u32,
    /// The syntax of the lines.
    pub shell: Shell,
    /// The tools of the project and their versions.
    pub tools: BTreeMap<ToolName, Version>,
    /// The folders that go first on the path.
    pub paths: Vec<PathBuf>,
    /// The lines to evaluate, none when the project has no tools.
    pub lines: Vec<String>,
    /// When the project has no tools, a sentence that says so, which text
    /// prints as a comment so that evaluating it does nothing, and `null`
    /// otherwise.
    pub empty: Option<String>,
}

/// The lines for `project`.
///
/// # Errors
///
/// When a tool of the project is not installed.
pub fn shell(
    sys: &dyn Sys,
    toolbox: &Toolbox,
    project: &Project,
    shell: Shell,
) -> Result<ToolShellView, Error> {
    let paths = toolbox.search_path(sys, project)?;
    let operating_system = toolbox.platform().operating_system;
    let lines = if paths.is_empty() {
        Vec::new()
    } else {
        vec![line(shell, operating_system, &paths)]
    };
    let tools = toolbox.resolve(project);
    let empty = tools
        .is_empty()
        .then(|| format!("{} has no tools", project.name));
    Ok(ToolShellView {
        v: 1,
        shell,
        tools,
        paths,
        lines,
        empty,
    })
}

/// The one line that prepends `paths` to the shell's `PATH`.
fn line(shell: Shell, operating_system: OperatingSystem, paths: &[PathBuf]) -> String {
    let quoted = |quote: fn(&str) -> String| -> Vec<String> {
        paths
            .iter()
            .map(|path| {
                let text = path.to_string_lossy();
                match operating_system {
                    OperatingSystem::Windows => quote(&text),
                    OperatingSystem::Linux | OperatingSystem::Macos => {
                        quote(&text.replace('\\', "/"))
                    }
                }
            })
            .collect()
    };
    match shell {
        Shell::Posix => format!("export PATH={}:\"$PATH\"", quoted(Command::quote).join(":")),
        Shell::Fish => format!("set -gx PATH {} $PATH", quoted(fish_quote).join(" ")),
        Shell::PowerShell => format!(
            "$env:PATH = {} + '{}' + $env:PATH",
            powershell_quote(&operating_system.join_paths(paths)),
            operating_system.path_separator()
        ),
    }
}

fn fish_quote(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn powershell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

impl Exits for ToolShellView {}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Vec<PathBuf> {
        vec![
            PathBuf::from("/tools/a b/bin"),
            PathBuf::from("/tools/it's/bin"),
        ]
    }

    #[test]
    fn a_posix_line_quotes_every_folder_and_keeps_the_old_path() {
        assert_eq!(
            line(Shell::Posix, OperatingSystem::Linux, &paths()),
            "export PATH='/tools/a b/bin':'/tools/it'\\''s/bin':\"$PATH\""
        );
    }

    #[test]
    fn a_fish_line_lists_the_folders_as_words() {
        assert_eq!(
            line(Shell::Fish, OperatingSystem::Linux, &paths()),
            "set -gx PATH '/tools/a b/bin' '/tools/it\\'s/bin' $PATH"
        );
    }

    #[test]
    fn a_powershell_line_joins_with_semicolons() {
        assert_eq!(
            line(Shell::PowerShell, OperatingSystem::Windows, &paths()),
            "$env:PATH = '/tools/a b/bin;/tools/it''s/bin' + ';' + $env:PATH"
        );
    }

    #[test]
    fn posix_lines_rewrite_backslashes_for_unix_targets() {
        let mixed = [PathBuf::from(r"/home/user\.urepo\tools\python\bin")];
        assert_eq!(
            line(Shell::Posix, OperatingSystem::Linux, &mixed),
            "export PATH='/home/user/.urepo/tools/python/bin':\"$PATH\""
        );
        assert_eq!(
            line(
                Shell::PowerShell,
                OperatingSystem::Windows,
                &[PathBuf::from(r"C:\tools\python\bin")]
            ),
            r"$env:PATH = 'C:\tools\python\bin' + ';' + $env:PATH"
        );
    }
}
