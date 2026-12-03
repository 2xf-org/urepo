//! The `[tools]` and `[env]` tables and the `ambient` list, which both the
//! root file and project files may hold.

use std::collections::BTreeMap;

use crate::config::reader::{Reader, Section};
use crate::model::{ToolName, VariableName, Version};

/// Reads `[tools]`: each key a tool, each value its exact version. Rust is
/// refused, since the cargo extension reads it from `rust-toolchain.toml`.
pub(crate) fn read_tools(
    reader: &mut Reader<'_>,
    top: &Section<'_>,
) -> BTreeMap<ToolName, Version> {
    let mut tools = BTreeMap::new();
    let Some(section) = reader.section(top, "tools") else {
        return tools;
    };
    for (key, _) in section.table.iter() {
        let name: Option<ToolName> = reader.parse_text(&section, key, key);
        let version: Option<Version> = reader.parsed(&section, key);
        if key == "rust" {
            reader.invalid(
                &section,
                key,
                "Rust is not written in [tools]; the cargo extension reads it from rust-toolchain.toml",
            );
        }
        if let (Some(name), Some(version)) = (name, version) {
            tools.insert(name, version);
        }
    }
    tools
}

/// Reads the top-level `ambient`: the variables every task of the file's
/// scope copies from the caller without hashing them.
pub(crate) fn read_ambient(reader: &mut Reader<'_>, top: &Section<'_>) -> Vec<VariableName> {
    reader.parsed_list(top, "ambient").unwrap_or_default()
}

/// Reads `[env]`: each key a variable, each value a string.
pub(crate) fn read_variables(
    reader: &mut Reader<'_>,
    top: &Section<'_>,
) -> BTreeMap<VariableName, String> {
    let mut variables = BTreeMap::new();
    let Some(section) = reader.section(top, "env") else {
        return variables;
    };
    for (key, _) in section.table.iter() {
        let name: Option<VariableName> = reader.parse_text(&section, key, key);
        let value = reader.string(&section, key);
        if let (Some(name), Some(value)) = (name, value) {
            variables.insert(name, value);
        }
    }
    variables
}
