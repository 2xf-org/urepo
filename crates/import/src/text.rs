//! Aligned text, as `urepo` prints its views.

use std::fmt::Write as _;

/// The space between two columns.
const GAP: &str = "  ";

/// Labelled lines: each label padded to the widest, then its value.
pub(crate) fn fields<'label>(rows: impl IntoIterator<Item = (&'label str, String)>) -> String {
    let rows: Vec<(&str, String)> = rows.into_iter().collect();
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    let mut output = String::new();
    for (index, (label, value)) in rows.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        let _ = write!(output, "{label:<width$}{GAP}{}", value.trim_end());
    }
    output
}

/// The names joined by commas, or `none`.
pub(crate) fn list(names: &[impl ToString]) -> String {
    if names.is_empty() {
        return "none".to_owned();
    }
    let names: Vec<String> = names.iter().map(ToString::to_string).collect();
    names.join(", ")
}

/// A header and rows of cells, printed in columns as wide as their widest cell.
#[derive(Debug)]
pub(crate) struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    /// A table with these column names.
    pub(crate) fn new<'name>(header: impl IntoIterator<Item = &'name str>) -> Self {
        Self {
            header: header.into_iter().map(str::to_owned).collect(),
            rows: Vec::new(),
        }
    }

    /// Adds a row with one cell for each column.
    pub(crate) fn push(&mut self, row: impl IntoIterator<Item = String>) {
        self.rows.push(row.into_iter().collect());
    }

    /// The table as lines, with no trailing spaces and no trailing line break.
    /// A column whose every cell is empty is left out, header and all.
    pub(crate) fn render(&self) -> String {
        let columns: Vec<usize> = (0..self.header.len())
            .filter(|column| {
                self.rows.is_empty() || self.rows.iter().any(|row| !row[*column].is_empty())
            })
            .collect();
        let widths: Vec<usize> = columns
            .iter()
            .map(|column| {
                self.rows
                    .iter()
                    .map(|row| row[*column].chars().count())
                    .chain([self.header[*column].chars().count()])
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut output = String::new();
        write_line(&mut output, &self.header, &columns, &widths);
        for row in &self.rows {
            output.push('\n');
            write_line(&mut output, row, &columns, &widths);
        }
        output
    }
}

/// Appends one row to `output`, each cell padded to its column's width, with
/// no trailing whitespace.
fn write_line(output: &mut String, cells: &[String], columns: &[usize], widths: &[usize]) {
    let start = output.len();
    for (index, (column, width)) in columns.iter().zip(widths).enumerate() {
        if index > 0 {
            output.push_str(GAP);
        }
        let _ = write!(output, "{:<width$}", cells[*column]);
    }
    let trimmed = output[start..].trim_end().len();
    output.truncate(start + trimmed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_align_their_values() {
        assert_eq!(
            fields([("translated", "1".to_owned()), ("to port", "2".to_owned())]),
            "translated  1\nto port     2"
        );
    }

    #[test]
    fn a_column_with_no_cell_is_left_out_and_no_line_ends_in_spaces() {
        let mut table = Table::new(["entry", "source", "reason"]);
        table.push(["tool é".to_owned(), String::new(), "x".to_owned()]);
        table.push(["task build".to_owned(), String::new(), String::new()]);
        assert_eq!(
            table.render(),
            "entry       reason\ntool é      x\ntask build"
        );
    }

    #[test]
    fn an_empty_list_is_none() {
        let none: [&str; 0] = [];
        assert_eq!(list(&none), "none");
        assert_eq!(list(&["a", "b"]), "a, b");
    }
}
