//! Generated lists committed beside the policies, compared byte for byte.

use std::path::Path;
use std::{env, fs};

/// A generated text that the repository keeps as a file.
#[derive(Debug)]
pub struct Committed;

impl Committed {
    /// Whether the caller asked to rewrite the lists instead of comparing them, with
    /// `UREPO_BLESS=1`.
    #[must_use]
    pub fn blessing() -> bool {
        env::var("UREPO_BLESS").as_deref() == Ok("1")
    }

    /// Compares `actual` with the file at `path`, or writes it there when `bless` is set. A
    /// difference comes back as the first line that differs, with its neighbours, and how to
    /// accept the change.
    ///
    /// # Errors
    ///
    /// The description of the first difference, when the file is missing or differs.
    ///
    /// # Panics
    ///
    /// If `bless` is set and the file cannot be written.
    pub fn check(path: &Path, actual: &str, bless: bool) -> Result<(), String> {
        if bless {
            fs::write(path, actual)
                .unwrap_or_else(|error| panic!("{} must be written: {error}", path.display()));
            return Ok(());
        }
        let expected = fs::read_to_string(path).unwrap_or_default();
        if expected == actual {
            return Ok(());
        }
        let expected_lines: Vec<&str> = expected.lines().collect();
        let actual_lines: Vec<&str> = actual.lines().collect();
        let first = expected_lines
            .iter()
            .zip(&actual_lines)
            .position(|(left, right)| left != right)
            .unwrap_or_else(|| expected_lines.len().min(actual_lines.len()));
        let shown = |lines: &[&str]| -> String {
            lines
                .iter()
                .enumerate()
                .skip(first.saturating_sub(2))
                .take(5)
                .map(|(index, line)| format!("  {:>5} {line}", index + 1))
                .collect::<Vec<_>>()
                .join("\n")
        };
        Err(format!(
            "{} differs from what the code gives, first at line {}.\ncommitted:\n{}\ngenerated:\n{}\n\
             If the change is meant, rewrite the file with UREPO_BLESS=1 and review its diff.",
            path.display(),
            first + 1,
            shown(&expected_lines),
            shown(&actual_lines),
        ))
    }

    /// Removes the committed file at `path`, whose list the code no longer gives.
    ///
    /// # Panics
    ///
    /// If the file cannot be removed.
    pub fn remove(path: &Path) {
        fs::remove_file(path)
            .unwrap_or_else(|error| panic!("{} must be removed: {error}", path.display()));
    }
}
