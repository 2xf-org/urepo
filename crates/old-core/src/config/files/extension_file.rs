//! A local extension: one TOML file in `.urepo/extensions`, with
//! `[extension]`, `[detect]`, and `[task.N]`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::config::problem::Problem;
use crate::config::reader::{Reader, Section};
use crate::config::tables::task_table::TaskTable;
use crate::model::{ExtensionName, TaskName};

/// The tables of an extension file.
const TOP_KEYS: [&str; 3] = ["extension", "detect", "task"];
const EXTENSION_KEYS: [&str; 2] = ["name", "schema"];
const DETECT_KEYS: [&str; 1] = ["file"];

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
        reader.finish(name.zip(schema).map(|(name, schema)| Self {
            name,
            schema,
            detect,
            tasks,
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
