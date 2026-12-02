//! Reading a TOML file key by key, collecting every problem with its line.
//!
//! Each file type walks its tables through a [`Reader`], which checks every
//! key against the keys its table knows and every value against its type,
//! and keeps going after a problem so that one error reports them all.

use std::ops::Range;
use std::str::FromStr;

use toml_edit::{Document, Item, TableLike, Value};

use crate::config::problem::{Problem, ProblemKind};
use crate::model::{NameError, relative_path};

/// What a key wants, as messages write it.
pub(crate) const STRING: &str = "a string";
pub(crate) const STRINGS: &str = "a list of strings";
pub(crate) const BOOLEAN: &str = "a boolean";
pub(crate) const INTEGER: &str = "an integer";
pub(crate) const TABLE: &str = "a table";
pub(crate) const RUN: &str = "a string or a list of strings";
pub(crate) const WAVES: &str = "a list of lists of strings";
pub(crate) const INSTANCES: &str = "a list of strings or a path";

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

    /// Parses the file, or records why it is not TOML.
    pub(crate) fn document(&mut self) -> Option<Document<&'source str>> {
        match Document::parse(self.source) {
            Ok(document) => Some(document),
            Err(error) => {
                let line = self.line(error.span());
                let reason = error.message().trim_end().to_owned();
                self.report(line, ProblemKind::Syntax { reason });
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

    /// Records a problem.
    pub(crate) fn report(&mut self, line: Option<usize>, kind: ProblemKind) {
        self.problems.push(Problem::new(line, kind));
    }

    /// Records that `key` of `section` breaks a rule.
    pub(crate) fn invalid(&mut self, section: &Section<'_>, key: &str, reason: impl Into<String>) {
        let line = self.key_line(section, key);
        self.report(
            line,
            ProblemKind::Invalid {
                key: section.key(key),
                reason: reason.into(),
            },
        );
    }

    /// Every problem found.
    pub(crate) fn into_problems(self) -> Vec<Problem> {
        self.problems
    }

    /// The value when the file has no problem, or every problem found. A
    /// value is `None` only when a problem says why.
    pub(crate) fn finish<T>(self, value: Option<T>) -> Result<T, Vec<Problem>> {
        match value {
            Some(value) if self.problems.is_empty() => Ok(value),
            _ => Err(self.problems),
        }
    }

    /// The line of the start of `span`.
    pub(crate) fn line(&self, span: Option<Range<usize>>) -> Option<usize> {
        let start = span?.start.min(self.source.len());
        Some(self.source[..start].matches('\n').count() + 1)
    }

    /// The line of `key` in `section`, or of the section when the key has
    /// no position.
    pub(crate) fn key_line(&self, section: &Section<'_>, key: &str) -> Option<usize> {
        let key_span = section.table.key(key).and_then(toml_edit::Key::span);
        let item_span = || section.table.get(key).and_then(Item::span);
        self.line(key_span.or_else(item_span)).or(section.line)
    }

    /// Records every key of `section` that is not in `known`.
    pub(crate) fn known_keys(&mut self, section: &Section<'_>, known: &[&str]) {
        for (key, _) in section.table.iter() {
            if !known.contains(&key) {
                let line = self.key_line(section, key);
                let nearest = nearest(key, known).map(str::to_owned);
                self.report(
                    line,
                    ProblemKind::UnknownKey {
                        key: section.key(key),
                        nearest,
                    },
                );
            }
        }
    }

    /// Records that `key` of `section` is required when it is absent.
    pub(crate) fn require<T>(
        &mut self,
        section: &Section<'_>,
        key: &str,
        value: Option<T>,
    ) -> Option<T> {
        if value.is_none() && section.table.get(key).is_none() {
            self.missing(section, key);
        }
        value
    }

    /// Records that the required `key` of `section` is absent.
    pub(crate) fn missing(&mut self, section: &Section<'_>, key: &str) {
        self.report(
            section.line,
            ProblemKind::Missing {
                key: section.key(key),
            },
        );
    }

    /// Records that `key` of `section` wants `wants`.
    pub(crate) fn wrong_type(&mut self, section: &Section<'_>, key: &str, wants: &'static str) {
        let line = self.key_line(section, key);
        self.report(
            line,
            ProblemKind::WrongType {
                key: section.key(key),
                wants,
            },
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

    /// The tables of the table at `key`, such as each `[task.N]` of `task`.
    pub(crate) fn sections<'document>(
        &mut self,
        section: &Section<'document>,
        key: &str,
    ) -> Vec<(&'document str, Section<'document>)> {
        match self.section(section, key) {
            Some(parent) => self.children(&parent),
            None => Vec::new(),
        }
    }

    /// The tables of `section`, each of its keys holding one.
    pub(crate) fn children<'document>(
        &mut self,
        section: &Section<'document>,
    ) -> Vec<(&'document str, Section<'document>)> {
        let mut children = Vec::new();
        for (name, item) in section.table.iter() {
            if let Some(child) = self.as_section(section, name, item) {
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

    /// Records a problem at `key` of `section` unless `path` is a path a
    /// configuration may name ([`relative_path::check`]) inside `folder`,
    /// such as `the project folder`.
    pub(crate) fn check_path(
        &mut self,
        section: &Section<'_>,
        key: &str,
        path: &str,
        folder: &str,
    ) {
        if let Err(reason) = relative_path::check(path) {
            self.invalid(
                section,
                key,
                format!("`{path}` is not a path inside {folder}: {reason}"),
            );
        }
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

    /// The integer at `key`, which is at least `minimum`.
    pub(crate) fn integer(
        &mut self,
        section: &Section<'_>,
        key: &str,
        minimum: u32,
    ) -> Option<u32> {
        let item = section.table.get(key)?;
        let Some(value) = item.as_integer() else {
            self.wrong_type(section, key, INTEGER);
            return None;
        };
        match u32::try_from(value) {
            Ok(value) if value >= minimum => Some(value),
            _ => {
                self.invalid(
                    section,
                    key,
                    format!("{value} is not between {minimum} and {}", u32::MAX),
                );
                None
            }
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

    /// The string at `key`, parsed.
    pub(crate) fn parsed<T>(&mut self, section: &Section<'_>, key: &str) -> Option<T>
    where
        T: FromStr<Err = NameError>,
    {
        let text = self.string(section, key)?;
        self.parse_text(section, key, &text)
    }

    /// The list of strings at `key`, each parsed. Every refused entry is
    /// recorded.
    pub(crate) fn parsed_list<T>(&mut self, section: &Section<'_>, key: &str) -> Option<Vec<T>>
    where
        T: FromStr<Err = NameError>,
    {
        let texts = self.strings(section, key)?;
        let parsed: Vec<Option<T>> = texts
            .iter()
            .map(|text| self.parse_text(section, key, text))
            .collect();
        parsed.into_iter().collect()
    }

    /// `text`, written at `key`, parsed.
    pub(crate) fn parse_text<T>(
        &mut self,
        section: &Section<'_>,
        key: &str,
        text: &str,
    ) -> Option<T>
    where
        T: FromStr<Err = NameError>,
    {
        match text.parse() {
            Ok(value) => Some(value),
            Err(error) => {
                self.invalid(section, key, error.to_string());
                None
            }
        }
    }

    /// `run`: one command, or a list of commands, none of them empty.
    pub(crate) fn run(&mut self, section: &Section<'_>, key: &str) -> Option<Vec<String>> {
        let item = section.table.get(key)?;
        let commands = match item.as_value() {
            Some(Value::String(command)) => Some(vec![command.value().clone()]),
            Some(Value::Array(array)) => array
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect(),
            _ => None,
        };
        let Some(commands) = commands else {
            self.wrong_type(section, key, RUN);
            return None;
        };
        if commands.is_empty() || commands.iter().any(|command| command.trim().is_empty()) {
            self.invalid(
                section,
                key,
                "every command is a non-empty string, and there is at least one",
            );
            return None;
        }
        Some(commands)
    }

    /// The list of lists of strings at `key`, such as `rollout`.
    pub(crate) fn string_lists(
        &mut self,
        section: &Section<'_>,
        key: &str,
    ) -> Option<Vec<Vec<String>>> {
        let item = section.table.get(key)?;
        let lists = item.as_array().and_then(|outer| {
            outer
                .iter()
                .map(|inner| {
                    inner
                        .as_array()?
                        .iter()
                        .map(|value| value.as_str().map(str::to_owned))
                        .collect()
                })
                .collect::<Option<Vec<Vec<String>>>>()
        });
        if lists.is_none() {
            self.wrong_type(section, key, WAVES);
        }
        lists
    }

    /// The item at `key`, for values of more than one type.
    pub(crate) fn item<'document>(
        &self,
        section: &Section<'document>,
        key: &str,
    ) -> Option<&'document Item> {
        section.table.get(key)
    }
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
        let mut current = vec![row + 1];
        for (column, right_character) in right.iter().enumerate() {
            let substitution = previous[column] + usize::from(left_character != *right_character);
            let deletion = previous[column + 1] + 1;
            let insertion = current[column] + 1;
            current.push(substitution.min(deletion).min(insertion));
        }
        previous = current;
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
        let known = ["name", "urepo", "extensions", "roots"];
        assert_eq!(nearest("extension", &known), Some("extensions"));
        assert_eq!(nearest("rots", &known), Some("roots"));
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
