//! A local extension: one TOML file in `.urepo/extensions`.
//!
//! Besides `[extension]`, `[detect]`, and `[task.N]`, a local extension may
//! name a command for any extension question in `[commands]`:
//!
//! ```toml
//! [commands]
//! discover = "tools/urepo/discover.py"
//! apply = "tools/release/apply.sh"
//! ```
//!
//! Each value is one command run via `sh -c` in the workspace root that reads
//! the JSON request on standard input and prints the JSON answer on standard
//! output. A question without a command is left unanswered.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::config::problem::Problem;
use crate::config::reader::{Reader, Section};
use crate::config::tables::task_table::TaskTable;
use crate::model::{ExtensionName, TaskName};

/// The tables of an extension file.
const TOP_KEYS: [&str; 4] = ["extension", "detect", "task", "commands"];
const EXTENSION_KEYS: [&str; 2] = ["name", "schema"];
const DETECT_KEYS: [&str; 1] = ["file"];
const COMMAND_KEYS: [&str; 7] = [
    "discover",
    "tasks",
    "inputs",
    "instances",
    "current",
    "plan",
    "apply",
];

/// The file `.urepo/extensions/<name>.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExtensionFile {
    /// `[extension] name`, which is also the file's name.
    pub name: ExtensionName,
    /// `[extension] schema`: the key schema version of the tasks it supplies.
    pub schema: u32,
    /// `[detect]`.
    pub detect: Option<DetectTable>,
    /// Each `[task.N]`: tasks of every project the extension detects.
    pub tasks: BTreeMap<TaskName, TaskTable>,
    /// `[commands]`.
    pub commands: CommandsTable,
    /// The line of `[extension]`.
    #[serde(skip)]
    pub line: Option<usize>,
}

/// `[detect]`: what makes a folder a project of the extension.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DetectTable {
    /// `file`: a folder that holds a file of this name is a project.
    pub file: String,
}

/// `[commands]`: the shell command that answers each extension question.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CommandsTable {
    /// Projects, their edges, and the files read to find them.
    pub discover: Option<String>,
    /// The tasks of one project.
    pub tasks: Option<String>,
    /// Extra files and values for the key of one task.
    pub inputs: Option<String>,
    /// The instances of a project in an environment.
    pub instances: Option<String>,
    /// The live commit of one instance.
    pub current: Option<String>,
    /// The steps a release would take.
    pub plan: Option<String>,
    /// Releases one instance.
    pub apply: Option<String>,
}

impl ExtensionFile {
    /// The folder of local extensions, relative to the workspace root.
    pub const FOLDER: &'static str = ".urepo/extensions";

    /// The path of the extension named `name`, relative to the workspace root.
    #[must_use]
    pub fn path(name: &ExtensionName) -> PathBuf {
        PathBuf::from(Self::FOLDER).join(format!("{name}.toml"))
    }

    /// Reads an extension file.
    ///
    /// # Errors
    ///
    /// Every problem of the file, when it has any.
    pub fn parse(source: &str) -> Result<Self, Vec<Problem>> {
        let mut reader = Reader::new(source);
        let Some(document) = reader.document() else {
            return Err(reader.into_problems());
        };
        let top = Reader::top(&document);
        reader.known_keys(&top, &TOP_KEYS);
        let extension = reader.section(&top, "extension");
        let extension = reader.require(&top, "extension", extension);
        let (name, schema, line) = match &extension {
            Some(section) => {
                reader.known_keys(section, &EXTENSION_KEYS);
                let name: Option<ExtensionName> = reader.parsed(section, "name");
                let name = reader.require(section, "name", name);
                let schema = reader.integer(section, "schema", 1);
                let schema = reader.require(section, "schema", schema);
                (name, schema, section.line)
            }
            None => (None, None, None),
        };
        let detect = reader
            .section(&top, "detect")
            .and_then(|section| read_detect(&mut reader, &section));
        let mut tasks = BTreeMap::new();
        for (key, section) in reader.sections(&top, "task") {
            let name: Option<TaskName> = reader.parse_text(&section, key, key);
            let table = TaskTable::read(&mut reader, &section, true);
            if let Some(name) = name {
                tasks.insert(name, table);
            }
        }
        let commands = reader
            .section(&top, "commands")
            .map(|section| read_commands(&mut reader, &section))
            .unwrap_or_default();
        reader.finish(name.zip(schema).map(|(name, schema)| Self {
            name,
            schema,
            detect,
            tasks,
            commands,
            line,
        }))
    }
}

/// Reads `[detect]`.
fn read_detect(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<DetectTable> {
    reader.known_keys(section, &DETECT_KEYS);
    let file = reader.string(section, "file");
    let file = reader.require(section, "file", file)?;
    if file.is_empty() || file.contains('/') {
        reader.invalid(section, "file", "a file name, without a folder");
    }
    Some(DetectTable { file })
}

/// Reads `[commands]`.
fn read_commands(reader: &mut Reader<'_>, section: &Section<'_>) -> CommandsTable {
    reader.known_keys(section, &COMMAND_KEYS);
    let mut command = |key: &str| {
        let command = reader.string(section, key)?;
        if command.trim().is_empty() {
            reader.invalid(section, key, "a command is not empty");
        }
        Some(command)
    };
    CommandsTable {
        discover: command("discover"),
        tasks: command("tasks"),
        inputs: command("inputs"),
        instances: command("instances"),
        current: command("current"),
        plan: command("plan"),
        apply: command("apply"),
    }
}
