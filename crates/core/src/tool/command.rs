//! Running a program with the tools of a project: `urepo tool run`.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_sys::{Command, Exit, Input, OperatingSystem, Output, Sys, Variables};

use crate::error::Error;
use crate::model::Project;
use crate::tool::toolbox::Toolbox;

impl Toolbox {
    /// The process `urepo tool run -- <program> <arguments>` starts: in
    /// `folder`, with the caller's whole environment, the tools of `project`
    /// first on the `PATH` and the caller's `PATH` after them, and with the
    /// input and output of `urepo`. Unlike a task, the program is the
    /// person's own command, so it sees what their shell would give it.
    ///
    /// # Errors
    ///
    /// When a tool of the project is not installed, or the world refuses a call.
    pub fn command(
        &self,
        sys: &dyn Sys,
        project: &Project,
        folder: &Path,
        program: &str,
        arguments: &[String],
    ) -> Result<Command, Error> {
        let folders = self.search_path(sys, project)?;
        let operating_system = self.platform().operating_system;
        let mut variables: BTreeMap<String, String> = Variables::all(sys).into();
        let mut inherited = None;
        variables.retain(|name, value| {
            let path = is_path(operating_system, name);
            if path {
                inherited = Some(value.clone());
            }
            !path
        });
        let mut path = operating_system.join_paths(&folders);
        if let Some(inherited) = inherited {
            if !path.is_empty() {
                path.push_str(operating_system.path_separator());
            }
            path.push_str(&inherited);
        }
        variables.insert("PATH".to_owned(), path);
        Ok(Command {
            program: program.to_owned(),
            arguments: arguments.to_vec(),
            folder: folder.to_path_buf(),
            variables,
            input: Input::Inherited,
            output: Output::Inherited,
        })
    }

    /// Runs [`Toolbox::command`] and waits for it. The exit status of
    /// `urepo tool run` is the program's.
    ///
    /// # Errors
    ///
    /// When a tool is not installed, or the program does not start.
    pub async fn run(
        &self,
        sys: &dyn Sys,
        project: &Project,
        folder: &Path,
        program: &str,
        arguments: &[String],
    ) -> Result<Exit, Error> {
        let command = self.command(sys, project, folder, program, arguments)?;
        let mut child = sys.spawn(command)?;
        Ok(child.finish().await?.exit)
    }
}

/// Whether `name` is the search path's variable, which Windows spells in any
/// case (`Path` is usual there).
fn is_path(operating_system: OperatingSystem, name: &str) -> bool {
    match operating_system {
        OperatingSystem::Windows => name.eq_ignore_ascii_case("PATH"),
        OperatingSystem::Linux | OperatingSystem::Macos => name == "PATH",
    }
}
