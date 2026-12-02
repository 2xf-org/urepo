//! Reading one mise task and deciding what, if anything, it becomes.

use std::collections::{BTreeMap, BTreeSet};

use toml_edit::{Item, Value};

use crate::import::mise_place::{self, Place};
use crate::import::mise_template;
use crate::model::{Pattern, relative_path};

/// What the translation of one task needs to know besides the task.
pub(crate) struct Context<'call> {
    /// The folder of the `mise.toml`, relative to the workspace root; empty
    /// for the workspace's.
    pub(crate) source: &'call str,
    /// The `[vars]` of that `mise.toml` with plain values.
    pub(crate) variables: &'call BTreeMap<String, String>,
    /// The folders of the workspace's projects.
    pub(crate) projects: &'call [String],
    /// Whether a path relative to the workspace root names a file or folder.
    pub(crate) exists: &'call dyn Fn(&str) -> bool,
}

/// One command of a translated `run`, before the tasks it calls are
/// resolved to addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RunPart {
    /// A command for `sh -c`.
    Command(String),
    /// A task to run at this position: `urepo task run <address>`.
    Task(String),
}

/// A script that an interpreter other than `sh` runs, which the import
/// writes to a file so that `run` is its path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Script {
    /// The file, relative to the workspace root.
    pub(crate) path: String,
    /// The script with its shebang.
    pub(crate) content: String,
}

/// A mise task that urepo can run with the same meaning, before its
/// dependencies are resolved to addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Analysis {
    /// The project and the name.
    pub(crate) place: Place,
    /// The commands.
    pub(crate) run: Vec<RunPart>,
    /// The script file to write, when `run` is its path.
    pub(crate) script: Option<Script>,
    /// `cache = false`, for a task that only runs other tasks.
    pub(crate) cache: Option<bool>,
    /// `description`.
    pub(crate) description: Option<String>,
    /// `confirm`.
    pub(crate) confirm: Option<String>,
    /// `sources`, as patterns of the project's folder.
    pub(crate) inputs: Option<Vec<Pattern>>,
    /// `outputs`, as globs of the project's folder.
    pub(crate) outputs: Option<Vec<String>>,
    /// The mise names of the tasks that finish first.
    pub(crate) dependencies: Vec<String>,
    /// The mise names of the tasks `run` calls after a command.
    pub(crate) called: Vec<String>,
    /// Keys that were not carried and do not change what the task does.
    pub(crate) notes: Vec<String>,
}

/// An entry of `run` as mise reads it.
enum Entry {
    Text(String),
    Tasks(Vec<String>),
}

/// The task `name` that `item` defines, as urepo would hold it.
///
/// # Errors
///
/// The reason the task must be ported by hand, written in urepo's
/// terminology with the matching urepo construct.
pub(crate) fn analyse(name: &str, item: &Item, context: &Context<'_>) -> Result<Analysis, String> {
    let table = item.as_table_like();
    let field = |key: &str| table.and_then(|table| table.get(key));
    if let Some(table) = table {
        for (key, _) in table.iter() {
            if let Some(reason) = unsupported(key) {
                return Err(reason);
            }
        }
    }
    let run_item = if table.is_some() {
        field("run")
    } else {
        Some(item)
    };
    if run_item.is_none() && field("depends").is_none() {
        return Err("it has no `run` and no `depends`".to_owned());
    }

    let dir = match field("dir") {
        Some(item) => Some(text(item, "dir", context)?),
        None => None,
    };
    let place = mise_place::place(name, dir.as_deref(), context.source, context.projects)?;

    let mut dependencies = Vec::new();
    if let Some(item) = field("depends") {
        for dependency in strings(item, "depends")? {
            if dependency.contains(char::is_whitespace) {
                return Err(format!(
                    "`depends` names `{dependency}`, a task with arguments: urepo runs a task without arguments"
                ));
            }
            dependencies.push(dependency);
        }
    }
    let mut parts = Vec::new();
    let mut called = Vec::new();
    for entry in run_item.map_or(Ok(Vec::new()), |item| entries(item, context))? {
        let tasks = match entry {
            Entry::Text(command) => match mise_run(&command)? {
                Some(tasks) => tasks,
                None => {
                    parts.push(RunPart::Command(command));
                    continue;
                }
            },
            Entry::Tasks(tasks) => tasks,
        };
        if parts.is_empty() {
            dependencies.extend(tasks);
        } else if let [task] = tasks.as_slice() {
            called.push(task.clone());
            parts.push(RunPart::Task(task.clone()));
        } else {
            return Err(
                "a `mise run` of several tasks comes after a command: write one `urepo task run` for each, in a `run` of your own"
                    .to_owned(),
            );
        }
    }
    let mut seen = BTreeSet::new();
    dependencies.retain(|dependency| seen.insert(dependency.clone()));

    let mut script = None;
    let mut cache = None;
    if parts.is_empty() {
        parts.push(RunPart::Command("true".to_owned()));
        cache = Some(false);
    }
    for part in &parts {
        let RunPart::Command(command) = part else {
            continue;
        };
        if command.split_whitespace().any(|word| word == "mise") {
            return Err(
                "a command calls `mise`: call `urepo task run <address>` for a task or `urepo tool run` for a tool"
                    .to_owned(),
            );
        }
        if command.contains("MISE_") {
            return Err(
                "a command reads a variable that only mise sets: write the value, or put it in the project's [env]"
                    .to_owned(),
            );
        }
        if place.moved
            && let Some(path) = names_path(command, context.exists)
        {
            return Err(format!(
                "a command names `{path}` relative to the workspace root, and the task now runs in the folder of `{}`: make the path relative to that folder",
                place.folder
            ));
        }
    }
    if let [RunPart::Command(command)] = parts.as_slice()
        && let Some(shebang) = command.strip_prefix("#!")
    {
        let interpreter = shebang.lines().next().unwrap_or_default().trim();
        if !matches!(
            interpreter,
            "/bin/sh" | "/usr/bin/sh" | "/usr/bin/env sh" | "/bin/env sh"
        ) {
            let file = script_file(name)?;
            let depth = if place.folder.is_empty() {
                0
            } else {
                place.folder.split('/').count()
            };
            let path = format!("{}{file}", "../".repeat(depth));
            let mut content = command.clone();
            if !content.ends_with('\n') {
                content.push('\n');
            }
            script = Some(Script {
                path: file,
                content,
            });
            parts = vec![RunPart::Command(path)];
        }
    } else if parts.iter().any(
        |part| matches!(part, RunPart::Command(command) if command.trim_start().starts_with("#!")),
    ) {
        return Err(
            "a script with a shebang sits beside other commands: put the script in a file of its own and run it"
                .to_owned(),
        );
    }

    let description = optional_text(field("description"), "description", context)?;
    let confirm = optional_text(field("confirm"), "confirm", context)?;
    let inputs = match field("sources") {
        Some(item) => Some(patterns(
            item,
            "sources",
            place.moved.then_some(&place),
            context,
        )?),
        None => None,
    };
    let outputs = match field("outputs") {
        Some(item) => Some(globs(
            item,
            "outputs",
            place.moved.then_some(&place),
            context,
        )?),
        None => None,
    };
    let notes = ["alias", "hide", "quiet", "silent"]
        .into_iter()
        .filter(|key| field(key).is_some())
        .map(|key| format!("`{key}` is not carried: urepo has no such key"))
        .collect();
    Ok(Analysis {
        place,
        run: parts,
        script,
        cache,
        description,
        confirm,
        inputs,
        outputs,
        dependencies,
        called,
        notes,
    })
}

/// The path of the file for a script, below `tools/tasks`.
fn script_file(name: &str) -> Result<String, String> {
    let file = name.replace(':', "-");
    if file
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
    {
        Ok(format!("tools/tasks/{file}"))
    } else {
        Err(format!(
            "its script cannot be written to a file named after `{name}`: write the script to a file and run it"
        ))
    }
}

/// Why a key of a mise task has no counterpart, and what urepo offers
/// instead, or `None` when the key is read or does not change what the task
/// does.
fn unsupported(key: &str) -> Option<String> {
    let reason = match key {
        "run" | "description" | "depends" | "dir" | "sources" | "outputs" | "confirm" | "alias"
        | "hide" | "quiet" | "silent" => return None,
        "run_windows" => {
            "urepo has one `run` for every platform, and the task has a `run_windows`: write one command that works on each platform, or a task for each"
        }
        "depends_post" => {
            "urepo has no task that runs after another one finishes, which `depends_post` asks for: make the later task name this one in its `after`, or end `run` with `urepo task run <address>`"
        }
        "wait_for" => {
            "urepo has no `wait_for`, which orders tasks without making one need the other: use `after`, which makes the task run"
        }
        "env" => {
            "a task has no environment of its own in urepo, and the task sets `env`: put the variables in the project's `[env]` when every task agrees, or write them in front of the command"
        }
        "tools" => "urepo has no per-task tools: pin the tool in the project's `[tools]`",
        "file" => {
            "the task is a script file, and urepo has no key that stands for one: write the script into `run`, or run the file by its path"
        }
        "shell" => {
            "urepo runs each command with `sh -c`, and the task names another shell: run the interpreter in `run`, or write a script file with its shebang"
        }
        _ => {
            return Some(format!("`{key}` has no counterpart in a task of urepo"));
        }
    };
    Some(reason.to_owned())
}

/// The entries of `run`.
fn entries(item: &Item, context: &Context<'_>) -> Result<Vec<Entry>, String> {
    let render = |text: &str| {
        mise_template::render(text, context.variables).map_err(|reason| {
            format!("`run`: {reason}: write the value out, or put it in a variable of [vars]")
        })
    };
    match item.as_value() {
        Some(Value::String(text)) => Ok(vec![Entry::Text(render(text.value())?)]),
        Some(Value::Array(array)) => array
            .iter()
            .map(|value| match value {
                Value::String(text) => Ok(Entry::Text(render(text.value())?)),
                Value::InlineTable(table) => {
                    let mut tasks = Vec::new();
                    for (key, value) in table.iter() {
                        match (key, value) {
                            ("task", Value::String(task)) => tasks.push(task.value().clone()),
                            ("tasks", Value::Array(list)) => {
                                for task in list {
                                    let task = task.as_str().ok_or_else(|| {
                                        "`run` names a task that is not a string".to_owned()
                                    })?;
                                    tasks.push(task.to_owned());
                                }
                            }
                            _ => {
                                return Err(format!(
                                    "`run` has an entry with `{key}`: urepo runs a task without arguments"
                                ));
                            }
                        }
                    }
                    Ok(Entry::Tasks(tasks))
                }
                _ => Err("`run` holds a value that is not a command or a task".to_owned()),
            })
            .collect(),
        _ => Err("`run` is not a string or a list".to_owned()),
    }
}

/// What makes a command a shell expression rather than one call.
const SHELL_OPERATORS: [&str; 7] = ["&&", "||", ";", "|", "$(", "`", ">"];

/// The task a `mise run <task>` command names, `None` for any other
/// command.
fn mise_run(command: &str) -> Result<Option<Vec<String>>, String> {
    let trimmed = command.trim();
    let Some(rest) = ["mise run ", "mise r "]
        .iter()
        .find_map(|prefix| trimmed.strip_prefix(prefix))
    else {
        return Ok(None);
    };
    let name = rest.trim();
    if SHELL_OPERATORS
        .iter()
        .any(|operator| name.contains(operator))
    {
        return Err(format!(
            "a command is `{trimmed}`, which calls `mise` inside a shell expression: make the \
             task wait for the mise task with `after`, and keep the rest of the command in its \
             `run`"
        ));
    }
    if name.is_empty() || name.contains(char::is_whitespace) || name.contains("--") {
        return Err(format!(
            "a command is `{trimmed}`, which runs a task with arguments: urepo runs a task without arguments"
        ));
    }
    Ok(Some(vec![name.to_owned()]))
}

/// The first word of `command` that holds a `/` and names an existing path.
fn names_path(command: &str, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    command
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'']))
        .map(|word| word.strip_prefix("./").unwrap_or(word))
        .find(|word| {
            word.contains('/')
                && !word.starts_with(['-', '$', '/'])
                && !word.contains("://")
                && exists(word)
        })
        .map(str::to_owned)
}

/// A string, or a list of strings, at `key`.
fn strings(item: &Item, key: &str) -> Result<Vec<String>, String> {
    match item.as_value() {
        Some(Value::String(text)) => Ok(vec![text.value().clone()]),
        Some(Value::Array(array)) => array
            .iter()
            .map(|value| {
                value.as_str().map(str::to_owned).ok_or_else(|| {
                    format!("`{key}` holds a table, which runs tasks together or with arguments")
                })
            })
            .collect(),
        _ => Err(format!("`{key}` is not a string or a list of strings")),
    }
}

/// The string at `key`, with its variables replaced.
fn text(item: &Item, key: &str, context: &Context<'_>) -> Result<String, String> {
    let text = item
        .as_str()
        .ok_or_else(|| format!("`{key}` is not a string"))?;
    mise_template::render(text, context.variables).map_err(|reason| format!("`{key}`: {reason}"))
}

/// The string at `key`, when there is one.
fn optional_text(
    item: Option<&Item>,
    key: &str,
    context: &Context<'_>,
) -> Result<Option<String>, String> {
    item.map(|item| text(item, key, context)).transpose()
}

/// The globs at `key`, rewritten from the workspace root to the project's
/// folder when the task is placed by its name.
fn globs(
    item: &Item,
    key: &str,
    moved: Option<&Place>,
    context: &Context<'_>,
) -> Result<Vec<String>, String> {
    let mut globs = Vec::new();
    for entry in strings(item, key)? {
        let entry = mise_template::render(&entry, context.variables)
            .map_err(|reason| format!("`{key}`: {reason}"))?;
        let (mark, glob) = match entry.strip_prefix('!') {
            Some(glob) => ("!", glob),
            None => ("", entry.as_str()),
        };
        let glob = glob.strip_prefix("./").unwrap_or(glob);
        let glob = match moved {
            Some(place) => glob
                .strip_prefix(place.folder.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .ok_or_else(|| {
                    format!(
                        "`{key}` names `{glob}`, outside the folder of `{}`",
                        place.folder
                    )
                })?,
            None => glob,
        };
        if relative_path::check(glob).is_err() {
            return Err(format!(
                "`{key}` names `{glob}`, which is not inside the project's folder"
            ));
        }
        globs.push(format!("{mark}{glob}"));
    }
    Ok(globs)
}

/// The patterns at `key`, as [`globs`] reads them.
fn patterns(
    item: &Item,
    key: &str,
    moved: Option<&Place>,
    context: &Context<'_>,
) -> Result<Vec<Pattern>, String> {
    globs(item, key, moved, context)?
        .iter()
        .map(|glob| {
            glob.parse::<Pattern>()
                .map_err(|error| format!("`{key}`: {}", error.reason))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mise_run_inside_a_shell_expression_is_named_as_one() {
        let reason = mise_run("mise run build && cargo clippy").unwrap_err();
        assert!(reason.contains("inside a shell expression"), "{reason}");
        assert!(!reason.contains("with arguments"), "{reason}");
    }

    #[test]
    fn a_mise_run_with_arguments_is_named_as_one() {
        let reason = mise_run("mise run test --verbose").unwrap_err();
        assert!(reason.contains("with arguments"), "{reason}");
    }
}
