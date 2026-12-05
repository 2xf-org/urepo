//! The variables that a task gets, and which of them it reads: one map, so
//! the key of a task follows the values that the task gets.

use std::collections::BTreeMap;

use urepo_api::{Config, Port, Programs, Shard, Task};
use urepo_sys::{Sys, Variables};

/// The variables of the machine that every task gets, and that are not part
/// of what it reads: the home folder, the folder for temporary files, the
/// language, and the terminal. `USERPROFILE`, `TEMP`, and `TMP` are the
/// first two on Windows.
const MACHINE: [&str; 7] = [
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "LANG",
    "TERM",
];

/// What a variable of `env` that the shell does not set reads as.
const UNSET: &str = "\u{0}unset";

/// The variable that gives a task its shard, such as `1/2`.
pub(crate) const SHARD: &str = "UREPO_SHARD";

/// The variables of one command, and the part of them that it reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Given {
    /// Every variable that the command gets.
    pub(crate) values: BTreeMap<String, String>,
    /// What stands for each variable that is part of what the task reads, by
    /// name. A new value runs the task again.
    pub(crate) read: BTreeMap<String, String>,
}

/// What a command of `task` gets, or of the install of a workspace when
/// `task` is `None`.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'asked> {
    /// The task, or `None` for an install.
    pub(crate) task: Option<&'asked Task>,
    /// Its shard.
    pub(crate) shard: Option<Shard>,
    /// The programs that the tools give it.
    pub(crate) programs: &'asked Programs,
    /// The ports of the worktree.
    pub(crate) ports: &'asked [Port],
}

/// The variables that `asked` gets, from the file and from the shell of
/// `sys`. A later source wins over an earlier one:
///
/// 1. The variables of the machine, and `PATH`.
/// 2. `passthrough`.
/// 3. The `env` and the `secrets` of the task.
/// 4. `[env]`.
/// 5. A variable for each port, and `UREPO_SHARD`.
///
/// The folders of the pinned tools then come first on `PATH`. What the task
/// reads is each value of `env` and `[env]`, and `UREPO_SHARD`. No path of
/// the machine is read: the `PATH` of the shell, `passthrough`, the folders
/// of the pinned tools, which the key holds by name, version, and checksum,
/// the machine, `secrets`, and the ports. A `PATH` of `[env]` is read as its
/// value. A variable in both `env` and `secrets` is read.
#[must_use]
pub(crate) fn given(sys: &dyn Sys, config: &Config, asked: Asked<'_>) -> Given {
    let mut sources: Vec<(String, String, Option<String>)> = Vec::new();
    let caller = |names: &[&str]| -> Vec<(String, String)> {
        names
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), sys.variable(name)?)))
            .collect()
    };
    let needed: BTreeMap<String, String> = Variables::none(sys).into();
    for (name, value) in needed.into_iter().chain(caller(&MACHINE)) {
        sources.push((name, value, None));
    }
    let passthrough: Vec<&str> = config.passthrough.iter().map(String::as_str).collect();
    for (name, value) in caller(&["PATH"]).into_iter().chain(caller(&passthrough)) {
        sources.push((name, value, None));
    }
    if let Some(task) = asked.task {
        let env: Vec<&str> = task.env.iter().map(String::as_str).collect();
        for (name, value) in caller(&env) {
            let read = Some(value.clone());
            sources.push((name, value, read));
        }
        for name in &task.env {
            if sys.variable(name).is_none() {
                sources.push((name.clone(), String::new(), Some(UNSET.to_owned())));
            }
        }
        let secrets: Vec<&str> = task
            .secrets
            .iter()
            .filter(|name| !task.env.contains(name))
            .map(String::as_str)
            .collect();
        for (name, value) in caller(&secrets) {
            sources.push((name, value, None));
        }
    }
    for (name, value) in &config.env {
        sources.push((name.clone(), value.clone(), Some(value.clone())));
    }
    for port in asked.ports {
        sources.push((port_variable(port), port.port.to_string(), None));
    }
    if let Some(shard) = asked.shard {
        let shard = shard.to_string();
        sources.push((SHARD.to_owned(), shard.clone(), Some(shard)));
    }
    let mut given = Given::default();
    for (name, value, read) in sources {
        match read {
            Some(read) => given.read.insert(name.clone(), read),
            None => given.read.remove(&name),
        };
        given.values.insert(name, value);
    }
    given.values.retain(|name, value| {
        !(value.is_empty() && given.read.get(name).is_some_and(|read| read == UNSET))
    });
    if !asked.programs.path.is_empty() {
        let separator = sys.platform().operating_system.path_separator();
        let mut path: Vec<String> = asked
            .programs
            .path
            .iter()
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        path.extend(given.values.get("PATH").cloned());
        given.values.insert("PATH".to_owned(), path.join(separator));
    }
    given
}

/// The variable of a port, such as `UREPO_PORT_A_DB`.
fn port_variable(port: &Port) -> String {
    let name = format!("UREPO_PORT_{}_{}", port.project, port.name);
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use urepo_sys::sim::{self, World};

    use super::*;

    fn given_in(world: &mut World, config: &Config, task: &Task) -> Given {
        world
            .run(async |sys| {
                given(
                    sys,
                    config,
                    Asked {
                        task: Some(task),
                        shard: None,
                        programs: &Programs::default(),
                        ports: &[],
                    },
                )
            })
            .finished()
            .unwrap()
    }

    #[test]
    fn the_task_reads_the_value_that_it_gets() {
        sim::check(|world| {
            world.set_variable("X", "shell");
            world.set_variable("HOME", "/home/mara");
            world.set_variable("LANG", "C");
            world.set_variable("TOKEN", "secret");
            world.set_variable("CI", "true");
            let mut config = Config::default();
            config.env.insert("X".to_owned(), "file".to_owned());
            config.passthrough = vec!["CI".to_owned()];
            let mut task = Task::new("test", vec!["pytest".to_owned()], "python");
            task.env = vec!["X".to_owned(), "GONE".to_owned()];
            task.secrets = vec!["TOKEN".to_owned()];
            let given = given_in(world, &config, &task);
            assert_eq!(given.values["X"], "file");
            assert_eq!(given.read["X"], "file");
            assert_eq!(given.values["HOME"], "/home/mara");
            assert_eq!(given.values["TOKEN"], "secret");
            assert_eq!(given.values["CI"], "true");
            assert!(!given.values.contains_key("GONE"));
            assert_eq!(given.read["GONE"], UNSET);
            for name in ["HOME", "LANG", "TOKEN", "CI"] {
                assert!(!given.read.contains_key(name), "{name} is read");
            }
        });
    }

    #[test]
    fn a_path_of_the_file_is_read_as_its_value_and_no_path_of_the_machine_is_read() {
        sim::check(|world| {
            world.set_variable("PATH", "/usr/bin");
            let mut config = Config {
                passthrough: vec!["PATH".to_owned()],
                ..Config::default()
            };
            let task = Task::new("test", vec!["pytest".to_owned()], "python");
            let shell = given_in(world, &config, &task);
            assert_eq!(shell.values["PATH"], "/usr/bin");
            assert!(!shell.read.contains_key("PATH"), "{:?}", shell.read);
            world.set_variable("PATH", "/usr/bin:/usr/sbin");
            assert_eq!(given_in(world, &config, &task).read, shell.read);
            let programs = Programs {
                path: vec![PathBuf::from("/home/mara/.urepo/tools/uv-1/bin")],
                ..Programs::default()
            };
            let pinned = world
                .run(async |sys| {
                    given(
                        sys,
                        &config,
                        Asked {
                            task: Some(&task),
                            shard: None,
                            programs: &programs,
                            ports: &[],
                        },
                    )
                })
                .finished()
                .unwrap();
            assert!(pinned.values["PATH"].starts_with("/home/mara/.urepo/tools/uv-1/bin"));
            assert_eq!(pinned.read, shell.read);
            config
                .env
                .insert("PATH".to_owned(), "/usr/bin:/sbin".to_owned());
            let file = given_in(world, &config, &task);
            assert_eq!(file.values["PATH"], "/usr/bin:/sbin");
            assert_eq!(file.read["PATH"], "/usr/bin:/sbin");
        });
    }

    #[test]
    fn a_variable_in_env_and_in_secrets_is_read() {
        sim::check(|world| {
            world.set_variable("X", "1");
            let mut task = Task::new("test", vec!["pytest".to_owned()], "python");
            task.env = vec!["X".to_owned()];
            task.secrets = vec!["X".to_owned()];
            let given = given_in(world, &Config::default(), &task);
            assert_eq!(given.values["X"], "1");
            assert_eq!(given.read["X"], "1");
        });
    }
}
