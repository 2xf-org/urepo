//! Running a program with the tools of a project: `urepo tool run`.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_sys::{Command, Exit, Input, OperatingSystem, Output, Overlay, Sys, Variables};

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
        let path = self.caller_path(sys, project)?;
        let mut variables: BTreeMap<String, String> = Variables::all(sys).into();
        if let Some(name) = &path.name {
            variables.remove(name);
        }
        variables.insert("PATH".to_owned(), path.value);
        Ok(Command {
            program: program.to_owned(),
            arguments: arguments.to_vec(),
            folder: folder.to_path_buf(),
            variables,
            input: Input::Inherited,
            output: Output::Inherited,
        })
    }

    /// `sys` with the tools of `project` first on the caller's `PATH`, so
    /// that every process started through it finds them, as
    /// [`Toolbox::command`] does, and sees the rest of the caller's
    /// environment.
    ///
    /// # Errors
    ///
    /// When a tool of the project is not installed.
    pub(crate) fn overlay<'sys>(
        &self,
        sys: &'sys dyn Sys,
        project: &Project,
    ) -> Result<Overlay<'sys>, Error> {
        let path = self.caller_path(sys, project)?;
        let name = path.name.unwrap_or_else(|| "PATH".to_owned());
        Ok(Overlay::new(sys).with_variable(name, path.value))
    }

    /// The tools of `project`, then the caller's `PATH`.
    fn caller_path(&self, sys: &dyn Sys, project: &Project) -> Result<CallerPath, Error> {
        let folders = self.search_path(sys, project)?;
        let operating_system = self.platform().operating_system;
        let inherited = sys
            .variables()
            .into_iter()
            .find(|(name, _)| is_path(operating_system, name));
        let mut value = operating_system.join_paths(&folders);
        let name = inherited.map(|(name, inherited)| {
            if !value.is_empty() {
                value.push_str(operating_system.path_separator());
            }
            value.push_str(&inherited);
            name
        });
        Ok(CallerPath { name, value })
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

/// The search path a process started with the tools of a project gets.
struct CallerPath {
    /// The name the caller spells its search path with, when it has one.
    name: Option<String>,
    /// The tools' folders, then the caller's search path.
    value: String,
}

/// Whether `name` is the search path's variable, which Windows spells in any
/// case (`Path` is usual there).
fn is_path(operating_system: OperatingSystem, name: &str) -> bool {
    match operating_system {
        OperatingSystem::Windows => name.eq_ignore_ascii_case("PATH"),
        OperatingSystem::Linux | OperatingSystem::Macos => name == "PATH",
    }
}
