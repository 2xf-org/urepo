//! What a task reads, and the key that stands for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::hash;
use crate::task::reason::Reason;

/// Everything that a task reads. Two runs with equal inputs give the same
/// result, so the hash of the inputs is the key of the result in the cache.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Inputs {
    /// The commands.
    pub(crate) command: Vec<String>,
    /// The hash of each file of the project, by its path from the folder of
    /// the project.
    pub(crate) files: BTreeMap<String, String>,
    /// For each project that it needs, the hash of its files and of the
    /// results of the tasks that the task waits for.
    pub(crate) needs: BTreeMap<String, String>,
    /// The version of each pinned tool.
    pub(crate) tools: BTreeMap<String, String>,
    /// The hash of the value of each variable of `[env]` and `env`.
    pub(crate) env: BTreeMap<String, String>,
    /// The files that the task writes.
    pub(crate) outputs: Vec<String>,
    /// The operating system and the processor.
    pub(crate) platform: String,
}

impl Inputs {
    /// The key of the result of a task with these inputs.
    pub(crate) fn key(&self) -> String {
        hash::json(self)
    }

    /// Why a task with these inputs runs, when it ran last with `last`. A
    /// file comes first, then a project that it needs, then the command, a
    /// tool, and a variable. When none of these changed, it is a first run.
    pub(crate) fn reason(&self, last: Option<&Self>) -> Reason {
        let Some(last) = last else {
            return Reason::FirstRun;
        };
        if let Some(path) = first_difference(&self.files, &last.files) {
            return Reason::File(path);
        }
        if let Some(project) = first_difference(&self.needs, &last.needs) {
            return Reason::Needs(project);
        }
        if self.command != last.command || self.outputs != last.outputs {
            return Reason::Command;
        }
        if let Some(name) = first_difference(&self.tools, &last.tools)
            && let Some(version) = self.tools.get(&name)
        {
            return Reason::Tool {
                name,
                version: version.clone(),
            };
        }
        if let Some(name) = first_difference(&self.env, &last.env) {
            return Reason::Variable(name);
        }
        Reason::FirstRun
    }
}

/// The first name, in order, that is in one map and not the other, or that
/// has another value.
fn first_difference(
    now: &BTreeMap<String, String>,
    last: &BTreeMap<String, String>,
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
            command: vec!["uv run --locked pytest".to_owned()],
            files: BTreeMap::from([("app.py".to_owned(), "1".to_owned())]),
            needs: BTreeMap::from([("d".to_owned(), "2".to_owned())]),
            tools: BTreeMap::from([("python".to_owned(), "3.11.14".to_owned())]),
            env: BTreeMap::new(),
            outputs: Vec::new(),
            platform: "linux-x86_64".to_owned(),
        }
    }

    #[test]
    fn equal_inputs_have_one_key_and_no_reason() {
        assert_eq!(inputs().key(), inputs().key());
        assert_eq!(inputs().reason(Some(&inputs())), Reason::FirstRun);
        assert_eq!(inputs().reason(None), Reason::FirstRun);
    }

    #[test]
    fn a_file_comes_before_a_project_that_it_needs() {
        let mut now = inputs();
        now.files.insert("app.py".to_owned(), "9".to_owned());
        now.needs.insert("d".to_owned(), "9".to_owned());
        assert_eq!(now.reason(Some(&inputs())).to_string(), "app.py changed");
        assert_ne!(now.key(), inputs().key());
    }

    #[test]
    fn each_change_has_its_reason() {
        let last = inputs();
        let mut now = inputs();
        now.files.remove("app.py");
        assert_eq!(now.reason(Some(&last)).to_string(), "app.py changed");
        let mut now = inputs();
        now.needs.insert("d".to_owned(), "9".to_owned());
        assert_eq!(now.reason(Some(&last)).to_string(), "needs d");
        let mut now = inputs();
        now.command = vec!["pytest".to_owned()];
        assert_eq!(now.reason(Some(&last)).to_string(), "command changed");
        let mut now = inputs();
        now.tools.insert("python".to_owned(), "3.13.2".to_owned());
        assert_eq!(now.reason(Some(&last)).to_string(), "python 3.13.2 is new");
        let mut now = inputs();
        now.env.insert("CI".to_owned(), "1".to_owned());
        assert_eq!(now.reason(Some(&last)).to_string(), "CI changed");
    }
}
