//! Tools: the programs at exact versions that `[tools]` pins, as
//! [`urepo_api::Tools`].
//!
//! This urepo installs no tool yet. A task runs the programs of the `PATH`
//! of the shell. [`Tools::programs`] says what stands for each program that
//! a task reads, and the key of the task asks only that: for each pinned
//! tool, the pinned version and the program that `PATH` gives, with its
//! size and the time it last changed, and the `PATH` of the shell for the
//! other programs. So a new program at the same path runs the task again.

use std::path::Path;

use urepo_api::{Config, ExtensionError, Pinned, Programs, Project, Task, Tools};
use urepo_sys::{BoxFuture, Kind, Sys};

use crate::checkout::Checkout;

/// How many symbolic links the search for the program of a tool follows.
const MOST_LINKS: usize = 16;

/// The programs of the `PATH` of the shell.
pub struct Shell<'shell> {
    sys: &'shell dyn Sys,
    config: &'shell Config,
}

/// The tools of `checkout`.
#[must_use]
pub fn open<'checkout>(checkout: &Checkout<'checkout>) -> Shell<'checkout> {
    Shell::new(checkout.sys, checkout.config)
}

impl<'shell> Shell<'shell> {
    /// The programs of the shell, for the tools that `config` pins.
    #[must_use]
    pub fn new(sys: &'shell dyn Sys, config: &'shell Config) -> Self {
        Self { sys, config }
    }

    /// The program named `name` that `PATH` gives, after symbolic links,
    /// with its size and the time it last changed, or `none`.
    fn program(&self, name: &str) -> String {
        let separator = self.sys.platform().operating_system.path_separator();
        let path = self.sys.variable("PATH").unwrap_or_default();
        path.split(separator)
            .filter(|folder| !folder.is_empty())
            .find_map(|folder| self.resolve(&Path::new(folder).join(name)))
            .unwrap_or_else(|| "none".to_owned())
    }

    /// The program at `path` after its symbolic links, or `None` when no
    /// file is there.
    fn resolve(&self, path: &Path) -> Option<String> {
        let mut path = path.to_path_buf();
        for _ in 0..MOST_LINKS {
            let metadata = self.sys.metadata(&path).ok()??;
            match metadata.kind {
                Kind::Link => {
                    let target = self.sys.read_link(&path).ok()?;
                    path = path
                        .parent()
                        .map_or(target.clone(), |folder| folder.join(target));
                }
                Kind::File => {
                    return Some(format!(
                        "{} {} {}",
                        path.to_string_lossy(),
                        metadata.size,
                        metadata.modified
                    ));
                }
                Kind::Folder => return None,
            }
        }
        None
    }
}

impl Tools for Shell<'_> {
    fn programs<'a>(
        &'a self,
        project: &'a Project,
        task: &'a Task,
    ) -> BoxFuture<'a, Result<Programs, ExtensionError>> {
        Box::pin(async move {
            if !project.tools.is_empty() {
                return Err(ExtensionError::not_built(format!(
                    "[project.{}.tools]",
                    project.name
                )));
            }
            let pinned = self
                .config
                .tools
                .iter()
                .filter(|tool| task.tools.contains(&tool.name))
                .map(|tool| Pinned {
                    name: tool.name.clone(),
                    version: tool.version.clone(),
                    program: self.program(&tool.name),
                })
                .collect();
            Ok(Programs {
                path: Vec::new(),
                pinned,
                shell: self.sys.variable("PATH").unwrap_or_default(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use urepo_api::Tool;
    use urepo_sys::sim::World;

    use super::*;

    fn program(world: &mut World, config: &Config) -> String {
        let project = Project {
            name: "c".to_owned(),
            path: "c".to_owned(),
            lang: "js".to_owned(),
            workspace: urepo_api::Workspace::default(),
            locked: None,
            needs: Vec::new(),
            deploy: None,
            tasks: Vec::new(),
            services: None,
            tools: Vec::new(),
        };
        let mut task = Task::new("build", vec!["npm run build".to_owned()], "js");
        task.tools = vec!["node".to_owned()];
        world
            .run(async |sys| {
                let programs = Shell::new(sys, config).programs(&project, &task).await;
                programs.unwrap().pinned[0].program.clone()
            })
            .finished()
            .unwrap()
    }

    #[test]
    fn a_new_program_at_the_same_path_is_a_new_program() {
        let mut world = World::new(3);
        world.set_variable("PATH", "/bin");
        world.files_mut().write("/bin/node", "v24");
        let config = Config {
            tools: vec![Tool {
                name: "node".to_owned(),
                version: "24.18.0".to_owned(),
            }],
            ..Config::default()
        };
        let before = program(&mut world, &config);
        assert!(before.starts_with("/bin/node "), "{before}");
        world.advance(Duration::from_secs(60));
        world.files_mut().write("/bin/node", "v24.1");
        assert_ne!(program(&mut world, &config), before);
    }
}
