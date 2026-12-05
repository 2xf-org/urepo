//! Reading a TOML file key by key, collecting every problem with its line.
//!
//! The reader checks every key against the keys that its table knows, and
//! every value against its type. It goes on after a problem, so that one
//! error reports them all.

use std::collections::BTreeMap;
use std::ops::Range;

use toml_edit::{Document, Item, Key, TableLike, Value};

use crate::config::problem::Problem;
use crate::words;

/// What a key wants, as messages write it.
pub(crate) const STRING: &str = "a string";
pub(crate) const STRINGS: &str = "a list of strings";
pub(crate) const BOOLEAN: &str = "true or false";
pub(crate) const TABLE: &str = "a table";
pub(crate) const RUN: &str = "a command or a list of commands";
pub(crate) const STRING_OR_TABLE: &str = "a string or a table";

/// A key of the old design in one table, and what corrects it.
pub(crate) struct Old {
    /// The key as the old design writes it.
    pub(crate) key: &'static str,
    /// What corrects it.
    pub(crate) fix: Fix,
}

/// The fix of a key of the old design.
pub(crate) enum Fix {
    /// Write this key of the same table in its place.
    Write(&'static str),
    /// These words.
    Say(&'static str),
}

/// A table of the file, with where it is.
pub(crate) struct Section<'document> {
    /// The keys and values of the table.
    pub(crate) table: &'document dyn TableLike,
    /// The dotted path of the table, empty at the top of the file.
    pub(crate) path: String,
    /// The line of its header or of its first key.
    pub(crate) line: Option<usize>,
}

impl Section<'_> {
    /// The dotted path of `key` in this table.
    pub(crate) fn key(&self, key: &str) -> String {
        if self.path.is_empty() {
            key.to_owned()
        } else {
            format!("{}.{key}", self.path)
        }
    }
}

/// Walks one file and collects its problems.
pub(crate) struct Reader<'source> {
    source: &'source str,
    /// The offset of each line break of `source`, in order.
    breaks: Vec<usize>,
    problems: Vec<Problem>,
}

impl<'source> Reader<'source> {
    /// A reader of `source`.
    pub(crate) fn new(source: &'source str) -> Self {
        Self {
            source,
            breaks: source
                .bytes()
                .enumerate()
                .filter(|(_, byte)| *byte == b'\n')
                .map(|(offset, _)| offset)
                .collect(),
            problems: Vec::new(),
        }
    }

    /// Parses the file, or notes why it is not TOML.
    pub(crate) fn document(&mut self) -> Option<Document<&'source str>> {
        match Document::parse(self.source) {
            Ok(document) => Some(document),
            Err(error) => {
                let line = self.line(error.span());
                let reason = error.message().trim_end().to_owned();
                let twice = error
                    .span()
                    .filter(|_| reason == "duplicate key")
                    .and_then(|span| self.source.get(span))
                    .map(|key| key.trim().trim_matches('"').to_owned());
                match (twice, line) {
                    (Some(key), Some(line)) => self.report(
                        Some(line),
                        format!("{key} is written two times"),
                        format!("remove line {line}"),
                    ),
                    _ => self.report(
                        line,
                        format!("this is not TOML: {reason}"),
                        "correct the line",
                    ),
                }
                None
            }
        }
    }

    /// The top table of a parsed file.
    pub(crate) fn top<'document>(
        document: &'document Document<&'source str>,
    ) -> Section<'document> {
        Section {
            table: document.as_table(),
            path: String::new(),
            line: Some(1),
        }
    }

    /// Notes a problem.
    pub(crate) fn report(
        &mut self,
        line: Option<usize>,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) {
        self.problems.push(Problem {
            line,
            message: message.into(),
            fix: fix.into(),
        });
    }

    /// Whether the file has no problem of its form so far, so that the rules
    /// of its values read what the file means.
    pub(crate) fn is_clean(&self) -> bool {
        self.problems.is_empty()
    }

    /// Every problem found, in the order of the file.
    pub(crate) fn into_problems(mut self) -> Vec<Problem> {
        self.problems.sort_by_key(|problem| problem.line);
        self.problems
    }

    /// The line of the start of `span`.
    pub(crate) fn line(&self, span: Option<Range<usize>>) -> Option<usize> {
        let start = span?.start.min(self.source.len());
        Some(self.breaks.partition_point(|offset| *offset < start) + 1)
    }

    /// The line of `key` in `section`, or of the section when the key has
    /// no position.
    pub(crate) fn key_line(&self, section: &Section<'_>, key: &str) -> Option<usize> {
        let key_span = section.table.key(key).and_then(Key::span);
        let item_span = || section.table.get(key).and_then(Item::span);
        self.line(key_span.or_else(item_span)).or(section.line)
    }

    /// Notes every key of `section` that is not in `known`. The fix of a
    /// key of the old design, in `old`, names what replaces it, and the fix
    /// of any other key is the known key nearest in spelling.
    pub(crate) fn known_keys(&mut self, section: &Section<'_>, known: &[&str], old: &[Old]) {
        for (key, _) in section.table.iter() {
            if !known.contains(&key) {
                self.unknown_key(section, key, known, old);
            }
        }
    }

    /// Notes that `key` of `section` is not a key of the file, with the
    /// fix that `old` gives it, or else the key of `known` nearest in
    /// spelling.
    pub(crate) fn unknown_key(
        &mut self,
        section: &Section<'_>,
        key: &str,
        known: &[&str],
        old: &[Old],
    ) {
        let line = self.key_line(section, key);
        let fix = if let Some(old) = old.iter().find(|old| old.key == key) {
            match old.fix {
                Fix::Write(new) => format!("write {}", section.key(new)),
                Fix::Say(words) => words.to_owned(),
            }
        } else {
            match words::nearest(key, known) {
                Some(nearest)
                    if words::edit_distance(key, nearest) <= 2
                        && section.table.contains_key(nearest) =>
                {
                    format!(
                        "add what {} holds to {}, and remove {}",
                        section.key(key),
                        section.key(nearest),
                        section.key(key)
                    )
                }
                Some(nearest) if words::edit_distance(key, nearest) <= 2 => {
                    format!("write {}", section.key(nearest))
                }
                _ => "remove it".to_owned(),
            }
        };
        self.report(
            line,
            format!("{} is not a key of urepo.toml", section.key(key)),
            fix,
        );
    }

    /// The line of each key and table below `section`, by its dotted path.
    pub(crate) fn lines(&self, section: &Section<'_>) -> BTreeMap<String, usize> {
        let mut lines = BTreeMap::new();
        self.add_lines(section.table, &section.path, &mut lines);
        lines
    }

    fn add_lines(&self, table: &dyn TableLike, path: &str, lines: &mut BTreeMap<String, usize>) {
        for (key, item) in table.iter() {
            let path = if path.is_empty() {
                key.to_owned()
            } else {
                format!("{path}.{key}")
            };
            let key_span = table.key(key).and_then(Key::span);
            let header = item.as_table().and_then(|table| table.span());
            if let Some(line) = self.line(header.or(key_span)) {
                lines.insert(path.clone(), line);
            }
            if let Some(child) = item.as_table_like() {
                self.add_lines(child, &path, lines);
            }
        }
    }

    /// Notes that `key` of `section` wants `wants`, with a line of that
    /// form as the fix.
    pub(crate) fn wrong_type(&mut self, section: &Section<'_>, key: &str, wants: &str) {
        let line = self.key_line(section, key);
        let fix = match wants {
            TABLE => format!("write {} as a table: [{}]", key, section.key(key)),
            _ => format!("write {key} = {}", example(section, key, wants)),
        };
        self.report(line, format!("{} is not {wants}", section.key(key)), fix);
    }

    /// Notes that the required `key` of `section` is absent.
    pub(crate) fn missing(&mut self, section: &Section<'_>, key: &str, example: &str) {
        self.report(
            section.line,
            format!("{} is missing", section.key(key)),
            format!("add {example}"),
        );
    }

    /// The table at `key`, or `None` when it is absent or not a table.
    pub(crate) fn section<'document>(
        &mut self,
        section: &Section<'document>,
        key: &str,
    ) -> Option<Section<'document>> {
        let item = section.table.get(key)?;
        self.as_section(section, key, item)
    }

    /// The tables of the table at `key`, such as each `[project.<name>]` of
    /// `project`.
    pub(crate) fn sections<'document>(
        &mut self,
        section: &Section<'document>,
        key: &str,
    ) -> Vec<(&'document str, Section<'document>)> {
        let Some(parent) = self.section(section, key) else {
            return Vec::new();
        };
        let mut children = Vec::new();
        for (name, item) in parent.table.iter() {
            if let Some(child) = self.as_section(&parent, name, item) {
                children.push((name, child));
            }
        }
        children
    }

    /// `item` as the table at `key` of `section`.
    pub(crate) fn as_section<'document>(
        &mut self,
        section: &Section<'document>,
        key: &str,
        item: &'document Item,
    ) -> Option<Section<'document>> {
        let Some(table) = item.as_table_like() else {
            self.wrong_type(section, key, TABLE);
            return None;
        };
        let line = self.key_line(section, key);
        let header = self.line(item.span());
        Some(Section {
            table,
            path: section.key(key),
            line: header.or(line),
        })
    }

    /// The string at `key`.
    pub(crate) fn string(&mut self, section: &Section<'_>, key: &str) -> Option<String> {
        let item = section.table.get(key)?;
        if let Some(text) = item.as_str() {
            Some(text.to_owned())
        } else {
            self.wrong_type(section, key, STRING);
            None
        }
    }

    /// The boolean at `key`.
    pub(crate) fn boolean(&mut self, section: &Section<'_>, key: &str) -> Option<bool> {
        let item = section.table.get(key)?;
        if let Some(value) = item.as_bool() {
            Some(value)
        } else {
            self.wrong_type(section, key, BOOLEAN);
            None
        }
    }

    /// The whole number at `key`, of `least` or more.
    pub(crate) fn whole(&mut self, section: &Section<'_>, key: &str, least: u32) -> Option<u32> {
        let item = section.table.get(key)?;
        let number = item
            .as_integer()
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| *number >= least);
        if number.is_none() {
            self.wrong_type(section, key, &format!("a whole number of {least} or more"));
        }
        number
    }

    /// The list of strings at `key`.
    pub(crate) fn strings(&mut self, section: &Section<'_>, key: &str) -> Option<Vec<String>> {
        let item = section.table.get(key)?;
        let strings = item.as_array().and_then(|array| {
            array
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect::<Option<Vec<String>>>()
        });
        if strings.is_none() {
            self.wrong_type(section, key, STRINGS);
        }
        strings
    }

    /// One command, or a list of commands, at `key`.
    pub(crate) fn run(&mut self, section: &Section<'_>, key: &str) -> Option<Vec<String>> {
        let item = section.table.get(key)?;
        let commands = run_of(item);
        if commands.is_none() {
            self.wrong_type(section, key, RUN);
        }
        commands
    }
}

/// `item` as one command or a list of commands, none of them empty.
pub(crate) fn run_of(item: &Item) -> Option<Vec<String>> {
    let commands: Vec<String> = match item.as_value()? {
        Value::String(command) => vec![command.value().clone()],
        Value::Array(array) => array
            .iter()
            .map(|value| value.as_str().map(str::to_owned))
            .collect::<Option<Vec<String>>>()?,
        _ => return None,
    };
    let empty = commands.is_empty() || commands.iter().any(|command| command.trim().is_empty());
    (!empty).then_some(commands)
}

/// A value of the form that `wants` names, for the fix of `key` of
/// `section`.
fn example(section: &Section<'_>, key: &str, wants: &str) -> String {
    let tools = section.path == "tools" || section.path.ends_with(".tools");
    match wants {
        STRING if tools => "\"<exact version>\"".to_owned(),
        STRING if section.path.is_empty() && key == "name" => {
            "\"<the name of the repository>\"".to_owned()
        }
        STRING => "\"<text>\"".to_owned(),
        STRINGS => "[\"<text>\"]".to_owned(),
        BOOLEAN => "true".to_owned(),
        STRING_OR_TABLE => "\"<deploy extension>\"".to_owned(),
        _ => match wants
            .strip_prefix("a whole number of ")
            .and_then(|rest| rest.strip_suffix(" or more"))
            .and_then(|least| least.parse::<u32>().ok())
        {
            Some(least) => (least + 1).to_string(),
            None => "\"<command>\"".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_counts_from_one() {
        let reader = Reader::new("a = 1\nb = 2\n");
        assert_eq!(reader.line(Some(0..1)), Some(1));
        assert_eq!(reader.line(Some(6..7)), Some(2));
        assert_eq!(reader.line(None), None);
    }
}

