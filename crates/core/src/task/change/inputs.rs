//! What a task reads, and the key that stands for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_api::{FILE, Reason};

use crate::hash;

/// Everything that can change the result of a task. Two runs with equal
/// inputs give the same result, so the hash of the inputs is the key of the
/// result in the cache.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Inputs {
    /// The version of urepo that read them. It is not part of the key, so
    /// a result outlives a new urepo when what the key holds is the same.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) urepo: String,
    /// The folder of the project, from the root of the repository, so two
    /// projects with the same files never share a result.
    pub(crate) project: String,
    /// The name of the task, such as `test`.
    pub(crate) task: String,
    /// The commands, with the words after `--`.
    pub(crate) command: Vec<String>,
    /// Every other key of the task, by key, such as `outputs`.
    pub(crate) keys: BTreeMap<String, Vec<String>>,
    /// The shard that runs, such as `1/2`, or `None` for the whole task.
    pub(crate) shard: Option<String>,
    /// The hash of each file of the project, with its executable bit, by its
    /// path from the folder of the project. A symbolic link is its target.
    /// It holds the files of a project inside its folder, and the files that
    /// `inputs` adds, and leaves out what `inputs` leaves out.
    pub(crate) files: BTreeMap<String, String>,
    /// The hash of each root file of its workspace, by its path from the root
    /// of the repository: each file that its language names, and each other
    /// file at the top of the folder of the workspace. The lockfile is what
    /// stands for the locked packages of the project, when its language
    /// gives that.
    pub(crate) root: BTreeMap<String, String>,
    /// For each project that it needs directly, the hash of its files, of
    /// the root files of its workspace, and of the same of each project that
    /// it needs in turn.
    pub(crate) needs: BTreeMap<String, String>,
    /// The key of each task that it waits for, by `project:task`.
    pub(crate) waits: BTreeMap<String, String>,
    /// Each pinned tool that the task reads, by name.
    pub(crate) tools: BTreeMap<String, Pinned>,
    /// The hash of each variable that the task gets and reads, from the
    /// values that it gets: `[env]`, `env`, and `UREPO_SHARD`.
    pub(crate) env: BTreeMap<String, String>,
    /// The operating system and the processor.
    pub(crate) platform: String,
}

/// A pinned tool, as a task reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Pinned {
    /// The version that the file pins.
    pub(crate) version: String,
    /// The checksum of the archive of the tool in the lock, or `none`.
    pub(crate) program: String,
}

impl Inputs {
    /// The key of the result of a task with these inputs.
    pub(crate) fn key(&self) -> String {
        if self.urepo.is_empty() {
            return hash::json(self);
        }
        let mut keyed = self.clone();
        keyed.urepo.clear();
        hash::json(&keyed)
    }

    /// Why a task with these inputs runs, when it ran last with `last`.
    ///
    /// What belongs to the task comes first: a file, a root file, the
    /// command, another key, a tool, and a variable. A project that it needs
    /// comes next, then a task that it waits for. With no `last`, or a
    /// `last` of another folder or task, it is a first run, and with no
    /// difference, its result was lost.
    pub(crate) fn reason(&self, last: Option<&Self>, needs: &[String]) -> Reason {
        let Some(last) = last.filter(|last| last.project == self.project && last.task == self.task)
        else {
            return Reason::FirstRun;
        };
        if last.urepo != self.urepo {
            // Another urepo may read the same disk in another way, so only
            // the bytes of a file are a true reason.
            let bytes = |found: &BTreeMap<String, String>| -> BTreeMap<String, String> {
                found
                    .iter()
                    .filter(|(_, read)| {
                        read.starts_with(['x', '-']) && read.as_bytes().get(1) == Some(&b' ')
                    })
                    .map(|(path, read)| (path.clone(), read.clone()))
                    .collect()
            };
            if let Some(path) = first_difference(&bytes(&self.files), &bytes(&last.files)) {
                return Reason::File(path);
            }
            if let Some(path) = first_difference(&bytes(&self.root), &bytes(&last.root)) {
                return Reason::File(path);
            }
            return Reason::Urepo;
        }
        if let Some(path) = first_difference(&self.files, &last.files) {
            return Reason::File(path);
        }
        if let Some(path) = first_difference(&self.root, &last.root) {
            return Reason::File(path);
        }
        if self.command != last.command {
            return Reason::Command;
        }
        if let Some(key) = first_difference(&self.keys, &last.keys) {
            return Reason::Key(key);
        }
        if let Some(name) = first_difference(&self.tools, &last.tools) {
            return match (self.tools.get(&name), last.tools.get(&name)) {
                (Some(now), Some(before)) if now.version == before.version => Reason::Program(name),
                (Some(pinned), _) => Reason::Tool {
                    version: pinned.version.clone(),
                    name,
                },
                (None, _) => Reason::Key("tools".to_owned()),
            };
        }
        if let Some(name) = first_difference(&self.env, &last.env) {
            return Reason::Variable(name);
        }
        if self.platform != last.platform {
            return Reason::Platform(self.platform.clone());
        }
        if !self.needs.keys().eq(last.needs.keys()) {
            // A link that a manifest adds or takes away changes the
            // manifest, which comes first, so this one is of the file.
            return Reason::File(FILE.to_owned());
        }
        if let Some(project) = first_difference(&self.needs, &last.needs) {
            return Reason::Needs(project);
        }
        if let Some(task) = first_difference(&self.waits, &last.waits) {
            let project = task
                .split_once(':')
                .map_or(task.as_str(), |(project, _)| project);
            if needs.iter().any(|needed| needed == project) {
                return Reason::Needs(project.to_owned());
            }
            return Reason::Waits(task);
        }
        Reason::Lost
    }
}

/// The first name, in order, that is in one map and not the other, or that
/// has another value.
fn first_difference<T: PartialEq>(
    now: &BTreeMap<String, T>,
    last: &BTreeMap<String, T>,
) -> Option<String> {
    now.keys()
        .chain(last.keys())
        .filter(|name| now.get(*name) != last.get(*name))
        .min()
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> Inputs {
        Inputs {
            urepo: "202612.4.7".to_owned(),
            project: "a".to_owned(),
            task: "test".to_owned(),
            command: vec!["uv run --locked pytest".to_owned()],
            keys: BTreeMap::from([("after".to_owned(), vec!["^test".to_owned()])]),
            files: BTreeMap::from([("app.py".to_owned(), "1".to_owned())]),
            root: BTreeMap::from([("uv.lock".to_owned(), "1".to_owned())]),
            needs: BTreeMap::from([("d".to_owned(), "2".to_owned())]),
            waits: BTreeMap::from([("d:test".to_owned(), "3".to_owned())]),
            tools: BTreeMap::from([(
                "python".to_owned(),
                Pinned {
                    version: "3.11.14".to_owned(),
                    program: "9f2c".to_owned(),
                },
            )]),
            env: BTreeMap::new(),
            shard: None,
            platform: "linux-x86_64".to_owned(),
        }
    }

    fn reason(change: impl FnOnce(&mut Inputs)) -> String {
        let mut now = inputs();
        change(&mut now);
        assert_ne!(now.key(), inputs().key(), "a change changes the key");
        now.reason(Some(&inputs()), &["d".to_owned()]).to_string()
    }

    #[test]
    fn equal_inputs_have_one_key_and_no_reason() {
        assert_eq!(inputs().key(), inputs().key());
        assert_eq!(inputs().reason(Some(&inputs()), &[]), Reason::Lost);
        assert_eq!(inputs().reason(None, &[]), Reason::FirstRun);
    }

    #[test]
    fn each_change_has_its_reason() {
        assert_eq!(
            reason(|now| {
                now.files.remove("app.py");
            }),
            "app.py changed"
        );
        assert_eq!(
            reason(|now| {
                now.root.insert("uv.lock".to_owned(), "9".to_owned());
            }),
            "uv.lock changed"
        );
        assert_eq!(
            reason(|now| now.command = vec!["pytest".to_owned()]),
            "command changed"
        );
        assert_eq!(
            reason(|now| {
                now.keys
                    .insert("outputs".to_owned(), vec!["dist".to_owned()]);
            }),
            "outputs changed"
        );
        assert_eq!(
            reason(|now| {
                if let Some(pinned) = now.tools.get_mut("python") {
                    pinned.version = "3.13.2".to_owned();
                }
            }),
            "python 3.13.2 is new"
        );
        assert_eq!(
            reason(|now| {
                if let Some(pinned) = now.tools.get_mut("python") {
                    pinned.program = "77ab".to_owned();
                }
            }),
            "python changed"
        );
        assert_eq!(
            reason(|now| {
                now.tools.remove("python");
            }),
            "tools changed"
        );
        assert_eq!(
            reason(|now| "macos-aarch64".clone_into(&mut now.platform)),
            "macos-aarch64 is new"
        );
        assert_eq!(
            reason(|now| {
                now.env.insert("CI".to_owned(), "1".to_owned());
            }),
            "CI changed"
        );
        assert_eq!(
            reason(|now| {
                now.needs.insert("d".to_owned(), "9".to_owned());
            }),
            "needs d"
        );
        assert_eq!(
            reason(|now| {
                now.waits.insert("d:test".to_owned(), "9".to_owned());
            }),
            "needs d"
        );
        assert_eq!(
            reason(|now| {
                now.waits.insert("a:build".to_owned(), "9".to_owned());
            }),
            "after a:build"
        );
    }

    #[test]
    fn a_link_that_the_file_takes_away_or_adds_is_a_change_of_the_file() {
        assert_eq!(
            reason(|now| {
                now.needs.remove("d");
            }),
            "urepo.toml changed"
        );
        assert_eq!(
            reason(|now| {
                now.needs.insert("e".to_owned(), "1".to_owned());
            }),
            "urepo.toml changed"
        );
    }

    #[test]
    fn a_new_urepo_keeps_the_key_and_names_only_a_file_whose_bytes_changed() {
        let mut new = inputs();
        "202701.1.0".clone_into(&mut new.urepo);
        assert_eq!(new.key(), inputs().key());
        let mut locked = new.clone();
        locked
            .root
            .insert("uv.lock".to_owned(), "locked a 2".to_owned());
        assert_eq!(locked.reason(Some(&inputs()), &[]), Reason::Urepo);
        let mut edited = new;
        edited.files.insert("app.py".to_owned(), "- 9f".to_owned());
        let mut last = inputs();
        last.files.insert("app.py".to_owned(), "- 3c".to_owned());
        assert_eq!(
            edited.reason(Some(&last), &[]),
            Reason::File("app.py".to_owned())
        );
    }

    #[test]
    fn another_project_or_task_with_the_same_files_has_another_key() {
        let mut moved = inputs();
        "b".clone_into(&mut moved.project);
        assert_ne!(moved.key(), inputs().key());
        assert_eq!(moved.reason(Some(&inputs()), &[]), Reason::FirstRun);
        let mut other = inputs();
        "lint".clone_into(&mut other.task);
        assert_ne!(other.key(), inputs().key());
    }

    #[test]
    fn what_belongs_to_the_task_comes_before_what_it_needs() {
        assert_eq!(
            reason(|now| {
                now.env.insert("X".to_owned(), "1".to_owned());
                now.needs.insert("d".to_owned(), "9".to_owned());
            }),
            "X changed"
        );
        assert_eq!(
            reason(|now| {
                now.files.insert("app.py".to_owned(), "9".to_owned());
                now.needs.insert("d".to_owned(), "9".to_owned());
            }),
            "app.py changed"
        );
    }
}
