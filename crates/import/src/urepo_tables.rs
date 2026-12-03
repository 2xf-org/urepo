//! Adding entries and tasks to the root file and to project files in place.

use toml_edit::{Array, DocumentMut, Item, Table, Value};

use urepo_core::config::TaskTable;

/// Whether `table` of `document` has `key`. A `table` that is not a table
/// counts as holding it, so that the import leaves it alone.
pub(crate) fn contains(document: &DocumentMut, table: &str, key: &str) -> bool {
    match document.get(table) {
        None => false,
        Some(item) => item
            .as_table_like()
            .is_none_or(|table| table.contains_key(key)),
    }
}

/// Sets `key` to `value` in `table` of `document`, which it creates with
/// `comment` above it when the file has none.
pub(crate) fn insert_entry(
    document: &mut DocumentMut,
    table: &str,
    comment: &str,
    key: &str,
    value: &str,
) {
    if document.get(table).is_none() {
        let mut created = Table::new();
        created.decor_mut().set_prefix(prefix(document, comment));
        document.insert(table, Item::Table(created));
    }
    if let Some(existing) = document.get_mut(table).and_then(Item::as_table_like_mut) {
        existing.insert(key, toml_edit::value(value));
    }
}

/// Adds `[task.<name>]` to `document`, with `comment` above it.
pub(crate) fn insert_task(document: &mut DocumentMut, name: &str, comment: &str, task: &TaskTable) {
    let mut table = task_table(task);
    table.decor_mut().set_prefix(prefix(document, comment));
    table.set_position(Some(next_position(document)));
    if document.get("task").is_none() {
        let mut parent = Table::new();
        parent.set_implicit(true);
        document.insert("task", Item::Table(parent));
    }
    if let Some(parent) = document.get_mut("task").and_then(Item::as_table_like_mut) {
        parent.insert(name, Item::Table(table));
    }
}

/// The position after every table of `document`, which puts a new table at
/// the end of the file.
fn next_position(document: &DocumentMut) -> isize {
    fn after(table: &Table) -> isize {
        let own = table.position().map_or(0, |position| position + 1);
        table
            .iter()
            .filter_map(|(_, item)| item.as_table())
            .map(after)
            .fold(own, isize::max)
    }
    after(document.as_table())
}

/// The comment lines for a table appended to `document`, after a blank line
/// unless the document is empty.
fn prefix(document: &DocumentMut, comment: &str) -> String {
    let blank = if document.as_table().is_empty()
        && document.trailing().as_str().is_none_or(str::is_empty)
    {
        ""
    } else {
        "\n"
    };
    format!("{blank}# {comment}\n")
}

/// Formats a task table in canonical key order.
fn task_table(task: &TaskTable) -> Table {
    let mut table = Table::new();
    if let Some(description) = &task.description {
        table.insert("description", toml_edit::value(description));
    }
    table.insert("run", Item::Value(run_value(&task.run)));
    if let Some(after) = &task.after {
        let references: Vec<String> = after.iter().map(ToString::to_string).collect();
        table.insert("after", Item::Value(list(&references)));
    }
    if let Some(inputs) = &task.inputs {
        let patterns: Vec<String> = inputs.iter().map(ToString::to_string).collect();
        table.insert("inputs", Item::Value(list(&patterns)));
    }
    if let Some(outputs) = &task.outputs {
        table.insert("outputs", Item::Value(list(outputs)));
    }
    if let Some(cache) = task.cache {
        table.insert("cache", toml_edit::value(cache));
    }
    if let Some(confirm) = &task.confirm {
        table.insert("confirm", toml_edit::value(confirm));
    }
    table
}

/// `run` as one string, or as a list with one command on each line.
fn run_value(run: &[String]) -> Value {
    match run {
        [one] => Value::from(one.as_str()),
        many => {
            let mut array = Array::new();
            for command in many {
                let mut value = Value::from(command.as_str());
                value.decor_mut().set_prefix("\n  ");
                array.push_formatted(value);
            }
            array.set_trailing("\n");
            array.set_trailing_comma(true);
            Value::Array(array)
        }
    }
}

/// A list of strings on one line.
fn list(entries: &[String]) -> Value {
    Value::Array(entries.iter().map(String::as_str).collect())
}
