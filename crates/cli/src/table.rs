//! An aligned table of text, the shape most views print.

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
    let mut output = String::with_capacity(rows.len() * (width + 16));
    for (index, (label, value)) in rows.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        if value.trim_end().is_empty() {
            output.push_str(label.trim_end());
        } else {
            let _ = write!(output, "{label:<width$}{GAP}{}", value.trim_end());
        }
    }
    output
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
        let row: Vec<String> = row.into_iter().collect();
        debug_assert_eq!(row.len(), self.header.len(), "a row has a cell per column");
        self.rows.push(row);
    }

    /// Whether the table has no row.
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The table as lines, with no trailing spaces and no trailing line break.
    /// A column whose every cell is empty is left out, header and all, when
    /// the table has rows.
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
        let row_width: usize = widths.iter().sum::<usize>() + columns.len() * GAP.len() + 1;
        let mut output = String::with_capacity((self.rows.len() + 1) * row_width);
        write_line(&mut output, &self.header, &columns, &widths);
        for row in &self.rows {
            output.push('\n');
            write_line(&mut output, row, &columns, &widths);
        }
        output
    }
}

/// Appends one row to `output`, padding each selected cell to its column width
/// and omitting trailing whitespace.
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
    fn columns_are_as_wide_as_their_widest_cell() {
        let mut table = Table::new(["project", "path"]);
        table.push(["hub/api".to_owned(), "apps/hub/api".to_owned()]);
        table.push(["web".to_owned(), "apps/web".to_owned()]);
        assert_eq!(
            table.render(),
            "project  path\nhub/api  apps/hub/api\nweb      apps/web"
        );
    }

    #[test]
    fn fields_align_their_values() {
        assert_eq!(
            fields([
                ("project", "api".to_owned()),
                ("path", "apps/api".to_owned())
            ]),
            "project  api\npath     apps/api"
        );
    }

    #[test]
    fn the_last_column_has_no_trailing_spaces() {
        let mut table = Table::new(["name", "note"]);
        table.push(["a".to_owned(), String::new()]);
        table.push(["bb".to_owned(), "x".to_owned()]);
        assert_eq!(table.render(), "name  note\na\nbb    x");
    }

    #[test]
    fn a_table_without_rows_is_its_header() {
        assert_eq!(Table::new(["name"]).render(), "name");
    }

    #[test]
    fn width_counts_characters_not_bytes() {
        let mut table = Table::new(["name", "x"]);
        table.push(["é".to_owned(), "1".to_owned()]);
        assert_eq!(table.render(), "name  x\né     1");
    }

    #[test]
    fn a_column_with_no_cell_is_left_out() {
        let mut table = Table::new(["task", "why", "state"]);
        table.push(["a:build".to_owned(), String::new(), "ran".to_owned()]);
        assert_eq!(table.render(), "task     state\na:build  ran");
    }
}
