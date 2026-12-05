//! Reading a TOML file key by key, collecting every problem with its line.
//!
//! The reader checks every key against the keys that its table knows, and
//! every value against its type. It goes on after a problem, so that one
//! error reports them all.

use std::ops::Range;

use toml_edit::{Document, Item, Key, TableLike, Value};

use crate::config::problem::Problem;

/// What a key wants, as messages write it.
pub(crate) const STRING: &str = "a string";
pub(crate) const STRINGS: &str = "a list of strings";
pub(crate) const BOOLEAN: &str = "true or false";
pub(crate) const TABLE: &str = "a table";
pub(crate) const RUN: &str = "a string or a list of strings";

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
    problems: Vec<Problem>,
}

impl<'source> Reader<'source> {
    /// A reader of `source`.
    pub(crate) const fn new(source: &'source str) -> Self {
        Self {
            source,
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
                self.report(
                    line,
                    format!("this is not TOML: {reason}"),
                    "correct the line",
                );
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

    /// Every problem found, in the order of the file.
    pub(crate) fn into_problems(mut self) -> Vec<Problem> {
        self.problems.sort_by_key(|problem| problem.line);
        self.problems
    }

    /// The line of the start of `span`.
    pub(crate) fn line(&self, span: Option<Range<usize>>) -> Option<usize> {
        let start = span?.start.min(self.source.len());
        Some(self.source[..start].matches('\n').count() + 1)
    }

    /// The line of `key` in `section`, or of the section when the key has
    /// no position.
    pub(crate) fn key_line(&self, section: &Section<'_>, key: &str) -> Option<usize> {
        let key_span = section.table.key(key).and_then(Key::span);
        let item_span = || section.table.get(key).and_then(Item::span);
        self.line(key_span.or_else(item_span)).or(section.line)
    }

    /// Notes every key of `section` that is not in `known`, with the known
    /// key nearest in spelling as its fix.
    pub(crate) fn known_keys(&mut self, section: &Section<'_>, known: &[&str]) {
        for (key, _) in section.table.iter() {
            if known.contains(&key) {
                continue;
            }
            let line = self.key_line(section, key);
            let fix = match nearest(key, known) {
                Some(nearest) if edit_distance(key, nearest) <= 2 => {
                    format!("write {}", section.key(nearest))
                }
                _ => "remove it".to_owned(),
            };
            self.report(
                line,
                format!("{} is not a key of urepo.toml", section.key(key)),
                fix,
            );
        }
    }

    /// Notes that `key` of `section` wants `wants`.
    pub(crate) fn wrong_type(&mut self, section: &Section<'_>, key: &str, wants: &str) {
        let line = self.key_line(section, key);
        self.report(
            line,
            format!("{} is not {wants}", section.key(key)),
            format!("give {} {wants}", section.key(key)),
        );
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

/// The word of `known` nearest to `word` in edit distance, the first on a tie.
pub(crate) fn nearest<'known>(word: &str, known: &[&'known str]) -> Option<&'known str> {
    known
        .iter()
        .min_by_key(|candidate| edit_distance(word, candidate))
        .copied()
}

/// The Levenshtein distance between `left` and `right`, in characters.
fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, left_character) in left.chars().enumerate() {
        let mut row_now = vec![row + 1];
        for (column, right_character) in right.iter().enumerate() {
            let substitution = previous[column] + usize::from(left_character != *right_character);
            let deletion = previous[column + 1] + 1;
            let insertion = row_now[column] + 1;
            row_now.push(substitution.min(deletion).min(insertion));
        }
        previous = row_now;
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_counts_insertions_deletions_and_substitutions() {
        assert_eq!(edit_distance("name", "name"), 0);
        assert_eq!(edit_distance("nmae", "name"), 2);
        assert_eq!(edit_distance("names", "name"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn the_nearest_key_is_the_closest_spelling() {
        let known = ["name", "urepo", "environments", "check"];
        assert_eq!(nearest("environment", &known), Some("environments"));
        assert_eq!(nearest("chek", &known), Some("check"));
        assert_eq!(nearest("anything", &[]), None);
    }

    #[test]
    fn a_line_counts_from_one() {
        let reader = Reader::new("a = 1\nb = 2\n");
        assert_eq!(reader.line(Some(0..1)), Some(1));
        assert_eq!(reader.line(Some(6..7)), Some(2));
        assert_eq!(reader.line(None), None);
    }
}
