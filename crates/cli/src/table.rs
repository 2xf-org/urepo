//! An aligned table of text, the shape that most outputs print.

use std::fmt::Write as _;

/// The space between two columns.
const GAP: usize = 3;

/// Rows of cells, printed in columns as wide as their widest cell, with no
/// space at the end of a line.
#[derive(Debug, Default)]
pub(crate) struct Table {
    rows: Vec<Vec<String>>,
    first: usize,
}

impl Table {
    /// A table whose first row is `header`.
    pub(crate) fn new<'name>(header: impl IntoIterator<Item = &'name str>) -> Self {
        let mut table = Self::default();
        table.push(header.into_iter().map(str::to_owned));
        table
    }

    /// Adds a row.
    pub(crate) fn push(&mut self, row: impl IntoIterator<Item = String>) {
        self.rows.push(row.into_iter().collect());
    }

    /// The width of the first column, before the gap.
    pub(crate) fn first_width(&self) -> usize {
        self.widths().first().copied().unwrap_or(0)
    }

    /// Makes the first column at least `width` wide, to align it with the
    /// first column of another table.
    pub(crate) fn align_first(&mut self, width: usize) {
        self.first = width;
    }

    fn widths(&self) -> Vec<usize> {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        (0..columns)
            .map(|column| {
                let widest = self
                    .rows
                    .iter()
                    .filter_map(|row| row.get(column))
                    .map(|cell| cell.chars().count())
                    .max()
                    .unwrap_or(0);
                if column == 0 {
                    widest.max(self.first)
                } else {
                    widest
                }
            })
            .collect()
    }

    /// The table as lines, each ending with a line break.
    pub(crate) fn render(&self) -> String {
        let widths = self.widths();
        let mut text = String::new();
        for row in &self.rows {
            let start = text.len();
            for (cell, width) in row.iter().zip(&widths) {
                let _ = write!(text, "{cell:<width$}", width = width + GAP);
            }
            let end = text[start..].trim_end().len();
            text.truncate(start + end);
            text.push('\n');
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_as_wide_as_their_widest_cell_and_three_more() {
        let mut table = Table::new(["project", "lang"]);
        table.push(["a".to_owned(), "python".to_owned()]);
        assert_eq!(table.render(), "project   lang\na         python\n");
    }

    #[test]
    fn a_line_ends_without_space() {
        let mut table = Table::default();
        table.push(["c:test".to_owned(), "ran".to_owned(), "3s".to_owned()]);
        table.push(["a:test".to_owned(), "cached".to_owned(), String::new()]);
        assert_eq!(table.render(), "c:test   ran      3s\na:test   cached\n");
    }

    #[test]
    fn width_counts_characters_not_bytes() {
        let mut table = Table::new(["name", "x"]);
        table.push(["é".to_owned(), "1".to_owned()]);
        assert_eq!(table.render(), "name   x\né      1\n");
    }

    #[test]
    fn a_first_column_aligns_with_another_table() {
        let mut table = Table::new(["task", "runs"]);
        table.align_first(5);
        assert_eq!(table.render(), "task    runs\n");
    }
}
