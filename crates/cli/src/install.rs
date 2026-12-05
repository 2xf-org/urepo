//! `urepo install`: install the pinned tools. And what urepo does when it
//! starts by another name, from an entry of `~/.urepo/bin`, or in a
//! repository that pins another version of urepo.

use std::path::Path;

use serde::Serialize;
use urepo_api::{Project, Tool};
use urepo_core::config;
use urepo_core::tool::{self, ToolError};
use urepo_sys::{BoxFuture, Command as Process, Input, OperatingSystem, Output, Sys, Variables};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::extensions;
use crate::failure::{self, Failure};
use crate::render::report::{Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;

/// `urepo install`.
pub(crate) const COMMAND: Command = Command {
    name: "install",
    summary: "Install the pinned tools",
    help: HELP,
    options: &[Opt::flag("--json")],
    run,
};

/// `urepo install --help`.
const HELP: &str = concat!(
    "Install the pinned tools.\n",
    "\n",
    "Usage: urepo install [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

/// The variable that counts how many entries of `~/.urepo/bin` started each
/// other, so that a name that starts itself stops.
const DEPTH: &str = "UREPO_SHIM";

/// How many entries can start each other before urepo stops.
const DEEPEST: u32 = 4;

/// The exit status of a name that no program has, as a shell gives it.
const NO_PROGRAM: u8 = 127;

fn run<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(install(sys, arguments))
}

/// What `urepo install` shows: one row for each pinned tool.
#[derive(Serialize)]
struct InstallView {
    tools: Vec<ToolRow>,
    /// The files that it wrote, as the last line of the text says.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<FileRow>,
}

#[derive(Serialize)]
struct ToolRow {
    tool: String,
    version: String,
    state: &'static str,
}

#[derive(Serialize)]
struct FileRow {
    file: &'static str,
    state: &'static str,
}

impl From<ToolError> for Failure {
    fn from(error: ToolError) -> Self {
        Self::failed(error.to_string())
    }
}

async fn install(sys: &dyn Sys, arguments: &Arguments) -> Outcome {
    let home = sys.home_folder()?.join(".urepo");
    let started = sys.current_folder()?;
    let view = if tool::name::root_of(sys, &started)?.is_none() {
        tool::refresh_entries(sys, &home)?;
        InstallView {
            tools: Vec::new(),
            files: Vec::new(),
        }
    } else {
        let repository = Repository::open(sys).await?;
        let had_lock = sys
            .metadata(&repository.root.join(tool::lock::LOCK))?
            .is_some();
        let done = tool::install(&repository.checkout(sys)).await?;
        InstallView {
            tools: done
                .tools
                .into_iter()
                .map(|installed| ToolRow {
                    tool: installed.tool.name,
                    version: installed.tool.version,
                    state: if installed.now { "installed" } else { "ready" },
                })
                .collect(),
            files: if done.lock_written {
                vec![FileRow {
                    file: tool::lock::LOCK,
                    state: if had_lock { "updated" } else { "wrote" },
                }]
            } else {
                Vec::new()
            },
        }
    };
    if arguments.json() {
        return Ok(Report::json(&view));
    }
    let mut table = Table::default();
    for row in &view.tools {
        table.push([row.tool.clone(), row.version.clone(), row.state.to_owned()]);
    }
    let mut out = table.render();
    for file in &view.files {
        out.push_str(&format!("\n{} {}\n", file.state, file.file));
    }
    Ok(Report::of(out))
}

/// What urepo does when it starts by the name of an entry of `~/.urepo/bin`,
/// such as `node`, or by any other name, such as `urepo` or the name of a
/// renamed binary, in a repository that pins another version of urepo.
/// `None` when it runs as itself.
pub(crate) async fn as_tool(sys: &dyn Sys) -> Option<Outcome> {
    let mut name = sys.program();
    if sys.platform().operating_system == OperatingSystem::Windows {
        name = name.to_lowercase();
    }
    let home = match sys.home_folder() {
        Ok(home) => home.join(".urepo"),
        Err(error) => return Some(Err(error.into())),
    };
    if name == "urepo" || !is_entry(sys, &home, &name) {
        return pinned_urepo(sys, &home).await;
    }
    Some(by_name(sys, &home, &name).await)
}

/// Whether `name` is an entry of `~/.urepo/bin`, with its extension on
/// Windows.
fn is_entry(sys: &dyn Sys, home: &Path, name: &str) -> bool {
    let folder = tool::entries::folder(home);
    [name.to_owned(), format!("{name}.exe")]
        .iter()
        .any(|file| sys.metadata(&folder.join(file)).ok().flatten().is_some())
}

/// Runs the urepo that the repository pins, when it is not this one.
async fn pinned_urepo(sys: &dyn Sys, home: &Path) -> Option<Outcome> {
    let started = sys.current_folder().ok()?;
    let root = tool::name::root_of(sys, &started).ok()??;
    let config = config::read(sys, &root, &extensions::known(&root)).ok()?;
    let version = env!("CARGO_PKG_VERSION");
    let lock = match tool::Lock::read(sys, &root) {
        Ok(lock) => lock,
        Err(error) => return Some(Err(error.into())),
    };
    let locked = lock.archive(tool::urepo::TOOL, &config.urepo, sys.platform());
    match tool::urepo::pinned(sys, home, &config.urepo, version, locked).await {
        Ok(None) => None,
        Ok(Some(program)) => {
            let variables = Variables::all(sys).with(tool::urepo::STARTED_AS, &config.urepo);
            Some(run_in_place(sys, &program, variables, &started).await)
        }
        Err(error) => Some(Err(error.into())),
    }
}

/// Runs the program that the name `name` gives in the folder of the command.
async fn by_name(sys: &dyn Sys, home: &Path, name: &str) -> Outcome {
    let depth: u32 = sys
        .variable(DEPTH)
        .and_then(|depth| depth.parse().ok())
        .unwrap_or(0);
    if depth >= DEEPEST {
        return Err(Failure::failed(format!(
            "{name} starts itself again through ~/.urepo/bin\n  fix: remove the other folder of PATH that starts {name} through urepo"
        )));
    }
    let started = sys.current_folder()?;
    let found = match tool::name::root_of(sys, &started)? {
        None => tool::name::find(sys, home, name, None).await?,
        Some(root) => {
            let config = config::read(sys, &root, &extensions::known(&root))?;
            let project = project_pins(sys, &config, &started).await?;
            let here = tool::name::Here {
                root: &root,
                config: &config,
                project: &project,
            };
            tool::name::find(sys, home, name, Some(&here)).await?
        }
    };
    let Some(found) = found else {
        return Err(Failure {
            message: format!(
                "{name} is not pinned here, and no other {name} is on PATH\n  fix: pin {name} in [tools] of urepo.toml"
            ),
            status: NO_PROGRAM,
        });
    };
    if let Some(aside) = &found.aside {
        crate::print(urepo_sys::Stream::Error, format!("{aside}\n").as_bytes());
    }
    let variables = Variables::all(sys)
        .with("PATH", found.path)
        .with(DEPTH, (depth + 1).to_string());
    run_in_place(sys, &found.program, variables, &started).await
}

/// The pins of the project whose folder holds `started`. Only a file that
/// pins tools for a project needs the projects, so only such a file finds
/// them.
async fn project_pins(
    sys: &dyn Sys,
    config: &urepo_api::Config,
    started: &Path,
) -> Result<Vec<Tool>, Failure> {
    if config
        .projects
        .values()
        .all(|project| project.tools.is_empty())
    {
        return Ok(Vec::new());
    }
    let repository = Repository::open(sys).await?;
    let holds = |project: &&Project| started.starts_with(repository.root.join(&project.path));
    Ok(repository
        .projects
        .iter()
        .filter(holds)
        .max_by_key(|project| project.path.len())
        .map(|project| project.tools.clone())
        .unwrap_or_default())
}

/// Runs `program` in place of urepo, with the words after the name.
async fn run_in_place(
    sys: &dyn Sys,
    program: &Path,
    variables: Variables,
    folder: &Path,
) -> Outcome {
    let shown = program.display().to_string();
    let command = Process {
        program: shown.clone(),
        arguments: sys.arguments(),
        folder: folder.to_path_buf(),
        variables: variables.into(),
        input: Input::Inherited,
        output: Output::Inherited,
    };
    let exit = sys
        .run_in_place(command)
        .await
        .map_err(|error| Failure::failed(format!("{error}\n  fix: check that {shown} can run")))?;
    Ok(Report {
        out: String::new(),
        err: String::new(),
        status: exit
            .status
            .and_then(|status| u8::try_from(status).ok())
            .unwrap_or(failure::FAILED),
    })
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    #[test]
    fn urepo_by_its_own_name_outside_a_repository_runs_as_itself() {
        let mut world = World::new(1);
        assert!(
            world
                .run(async |sys| as_tool(sys).await.is_none())
                .finished()
                .expect("it ends")
        );
    }

    #[test]
    fn a_renamed_urepo_runs_as_itself() {
        let mut world = World::new(1);
        world.set_program("urepo-202612");
        assert!(
            world
                .run(async |sys| as_tool(sys).await.is_none())
                .finished()
                .expect("it ends")
        );
    }

    #[test]
    fn a_name_that_no_program_has_fails_as_a_shell_does() {
        let mut world = World::new(1);
        world.set_program("node");
        world
            .files_mut()
            .write("/home/user/.urepo/bin/node", "urepo");
        world.set_variable("PATH", "/usr/bin");
        let outcome = world
            .run(async |sys| as_tool(sys).await)
            .finished()
            .flatten()
            .expect("node is a name");
        let failure = outcome.expect_err("no node is there");
        assert_eq!(failure.status, NO_PROGRAM);
        assert_eq!(
            failure.message,
            "node is not pinned here, and no other node is on PATH\n  fix: pin node in [tools] of urepo.toml"
        );
    }

    #[test]
    fn a_name_that_starts_itself_stops() {
        let mut world = World::new(1);
        world.set_program("node");
        world
            .files_mut()
            .write("/home/user/.urepo/bin/node", "urepo");
        world.set_variable(DEPTH, "4");
        let outcome = world
            .run(async |sys| as_tool(sys).await)
            .finished()
            .flatten()
            .expect("node is a name");
        assert!(outcome.is_err_and(|failure| failure.message.contains("starts itself again")));
    }
}
