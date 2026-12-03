//! A `[task.N]` table as a project file, an extension file, or a `tasks`
//! answer states it.

use serde::{Deserialize, Deserializer, Serialize};

use crate::config::reader::{Reader, Section};
use crate::model::relative_path;
use crate::model::{
    ImageName, Pattern, PlatformScope, Supplier, Task, TaskName, TaskReference, VariableName,
};

/// The keys `[task.N]` knows.
pub(crate) const TASK_KEYS: [&str; 16] = [
    "run",
    "description",
    "after",
    "inputs",
    "outputs",
    "pass",
    "secrets",
    "ambient",
    "images",
    "cache",
    "local",
    "confirm",
    "platform",
    "runner",
    "cpus",
    "exclusive",
];

/// A task as written: `run` and the keys its author set. The same type reads
/// a TOML table and a task of a `tasks` answer, where an unknown key is
/// refused as well.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskTable {
    /// The commands; one string is a list of one.
    #[serde(deserialize_with = "one_or_many")]
    pub run: Vec<String>,
    /// One line for `urepo task list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The tasks that finish first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Vec<TaskReference>>,
    /// The input patterns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<Pattern>>,
    /// The output globs.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "checked_outputs"
    )]
    pub outputs: Option<Vec<String>>,
    /// Variables hashed by value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<Vec<VariableName>>,
    /// Variables hashed by name, which keep the result local.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<Vec<VariableName>>,
    /// Variables copied from the caller and kept out of the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<Vec<VariableName>>,
    /// Images whose keys join the task's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<ImageName>>,
    /// When false, always run and never record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<bool>,
    /// When true, never write the result to the shared store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<bool>,
    /// Text to confirm before running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    /// `host` or `any`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<PlatformScope>,
    /// The runner label for continuous integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// Processors the task uses, at least 1.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "checked_cpus"
    )]
    pub cpus: Option<u32>,
    /// When true, run with nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusive: Option<bool>,
}

impl TaskTable {
    /// The task named `name` that `supplier` states, with default task options
    /// applied.
    #[must_use]
    pub fn to_task(&self, name: TaskName, supplier: Supplier) -> Task {
        Task {
            name,
            run: self.run.clone(),
            description: self.description.clone(),
            after: self.after.clone().unwrap_or_default(),
            inputs: self.inputs.clone().unwrap_or_else(Pattern::defaults),
            outputs: self.outputs.clone().unwrap_or_default(),
            pass: self.pass.clone().unwrap_or_default(),
            secrets: self.secrets.clone().unwrap_or_default(),
            ambient: self.ambient.clone().unwrap_or_default(),
            images: self.images.clone().unwrap_or_default(),
            cache: self.cache.unwrap_or(true),
            local: self.local.unwrap_or(false),
            confirm: self.confirm.clone(),
            platform: self.platform.unwrap_or_default(),
            runner: self.runner.clone(),
            cpus: self.cpus.unwrap_or(1),
            exclusive: self.exclusive.unwrap_or(false),
            supplier,
        }
    }

    /// `task` with every key this table states put in place of the task's own:
    /// a project file's `[task.N]` without `run`, over the task an extension
    /// infers. The task keeps its supplier. Stating `outputs` without `cache`
    /// caches the task, since an extension leaves a task it cannot name the
    /// outputs of uncached.
    #[must_use]
    pub fn extend(&self, task: Task) -> Task {
        Task {
            run: if self.run.is_empty() {
                task.run
            } else {
                self.run.clone()
            },
            description: self.description.clone().or(task.description),
            after: self.after.clone().unwrap_or(task.after),
            inputs: self.inputs.clone().unwrap_or(task.inputs),
            outputs: self.outputs.clone().unwrap_or(task.outputs),
            pass: self.pass.clone().unwrap_or(task.pass),
            secrets: self.secrets.clone().unwrap_or(task.secrets),
            ambient: self.ambient.clone().unwrap_or(task.ambient),
            images: self.images.clone().unwrap_or(task.images),
            cache: self.cache.unwrap_or(
                self.outputs
                    .as_ref()
                    .is_some_and(|outputs| !outputs.is_empty())
                    || task.cache,
            ),
            local: self.local.unwrap_or(task.local),
            confirm: self.confirm.clone().or(task.confirm),
            platform: self.platform.unwrap_or(task.platform),
            runner: self.runner.clone().or(task.runner),
            cpus: self.cpus.unwrap_or(task.cpus),
            exclusive: self.exclusive.unwrap_or(task.exclusive),
            ..task
        }
    }

    /// Reads the table at `section`, recording every problem; with problems,
    /// the value is incomplete and the file is refused. When `run` is not
    /// `required`, a table without it reads with an empty `run`: a project
    /// file's table that extends an inferred task.
    pub(crate) fn read(reader: &mut Reader<'_>, section: &Section<'_>, required: bool) -> Self {
        reader.known_keys(section, &TASK_KEYS);
        let run = reader.run(section, "run");
        let run = if required {
            reader.require(section, "run", run)
        } else {
            run
        };
        let outputs = reader.strings(section, "outputs");
        if let Some(outputs) = &outputs {
            for output in outputs {
                if relative_path::check(output).is_err() {
                    reader.invalid(
                        section,
                        "outputs",
                        format!("`{output}` is not a glob inside the project folder"),
                    );
                }
            }
        }
        Self {
            run: run.unwrap_or_default(),
            description: reader.string(section, "description"),
            after: reader.parsed_list(section, "after"),
            inputs: reader.parsed_list(section, "inputs"),
            outputs,
            pass: reader.parsed_list(section, "pass"),
            secrets: reader.parsed_list(section, "secrets"),
            ambient: reader.parsed_list(section, "ambient"),
            images: reader.parsed_list(section, "images"),
            cache: reader.boolean(section, "cache"),
            local: reader.boolean(section, "local"),
            confirm: reader.string(section, "confirm"),
            platform: reader.parsed(section, "platform"),
            runner: reader.string(section, "runner"),
            cpus: reader.integer(section, "cpus", 1),
            exclusive: reader.boolean(section, "exclusive"),
        }
    }
}

/// Reads `run` from JSON: one string or a list of strings, non-empty and
/// containing no blank command, matching [`Reader::run`].
fn one_or_many<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Run {
        One(String),
        Many(Vec<String>),
    }
    let commands = match Run::deserialize(deserializer)? {
        Run::One(command) => vec![command],
        Run::Many(commands) => commands,
    };
    if commands.is_empty() || commands.iter().any(|command| command.trim().is_empty()) {
        return Err(serde::de::Error::custom(
            "every command in `run` must be a non-empty string, and there must be at least one",
        ));
    }
    Ok(commands)
}

/// Validates each output glob in JSON stays inside the project folder,
/// matching [`TaskTable::read`].
fn checked_outputs<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error> {
    let outputs: Option<Vec<String>> = Option::deserialize(deserializer)?;
    if let Some(outputs) = &outputs {
        for output in outputs {
            if relative_path::check(output).is_err() {
                return Err(serde::de::Error::custom(format!(
                    "`{output}` is not a glob inside the project folder"
                )));
            }
        }
    }
    Ok(outputs)
}

/// Validates `cpus` in JSON is at least 1, matching [`TaskTable::read`].
fn checked_cpus<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    let cpus: Option<u32> = Option::deserialize(deserializer)?;
    if cpus == Some(0) {
        return Err(serde::de::Error::custom("`cpus` must be at least 1"));
    }
    Ok(cpus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unset_key_takes_its_default() {
        let table = TaskTable {
            run: vec!["make".to_owned()],
            ..TaskTable::default()
        };
        let task = table.to_task("build".parse().unwrap(), Supplier::Explicit);
        assert_eq!(task.inputs, Pattern::defaults());
        assert!(task.cache);
        assert!(!task.local);
        assert!(!task.exclusive);
        assert_eq!(task.cpus, 1);
        assert_eq!(task.platform, PlatformScope::Host);
        assert!(task.after.is_empty() && task.outputs.is_empty());
    }

    #[test]
    fn json_deserialization_enforces_run_outputs_and_cpus_rules() {
        assert!(serde_json::from_str::<TaskTable>(r#"{"run":[]}"#).is_err());
        assert!(serde_json::from_str::<TaskTable>(r#"{"run":"   "}"#).is_err());
        assert!(serde_json::from_str::<TaskTable>(r#"{"run":["make",""]}"#).is_err());
        assert!(serde_json::from_str::<TaskTable>(r#"{"run":"make","outputs":["../x"]}"#).is_err());
        assert!(serde_json::from_str::<TaskTable>(r#"{"run":"make","cpus":0}"#).is_err());
        let valid: TaskTable =
            serde_json::from_str(r#"{"run":"make","outputs":["dist/**"],"cpus":2}"#).unwrap();
        assert_eq!(valid.run, ["make"]);
        assert_eq!(valid.cpus, Some(2));
    }

    /// Checks that extending a task replaces only the keys the table states, keeps the
    /// supplier, and that `outputs` without `cache` caches a task inferred as uncached.
    #[test]
    fn extending_keeps_the_rest_and_outputs_cache_the_task() {
        let inferred = TaskTable {
            run: vec!["npm run build".to_owned()],
            cache: Some(false),
            ..TaskTable::default()
        }
        .to_task(
            "build".parse().unwrap(),
            Supplier::Extension {
                name: "js".parse().unwrap(),
                schema: 1,
            },
        );
        let outputs = TaskTable {
            outputs: Some(vec!["build".to_owned()]),
            ..TaskTable::default()
        };
        let extended = outputs.extend(inferred.clone());
        assert_eq!(extended.run, ["npm run build"]);
        assert_eq!(extended.outputs, ["build"]);
        assert!(extended.cache);
        assert_eq!(extended.supplier.id(), "js");
        let uncached = TaskTable {
            outputs: Some(vec!["build".to_owned()]),
            cache: Some(false),
            ..TaskTable::default()
        };
        assert!(!uncached.extend(inferred).cache);
    }
}
