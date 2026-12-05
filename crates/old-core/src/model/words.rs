//! Values written into a sentence: names joined as a person reads them, and
//! counts with their noun.

use std::fmt::Display;

/// The names joined as a sentence writes them: `a`, `a and b`, `a, b and
/// c`, or `none` when there are none.
#[must_use]
pub fn names<T: Display>(names: impl IntoIterator<Item = T>) -> String {
    let names: Vec<String> = names.into_iter().map(|name| name.to_string()).collect();
    match names.as_slice() {
        [] => "none".to_owned(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// `number` with its noun: `1 problem`, `0 problems`, `2 problems`.
#[must_use]
pub fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

/// A duration of `milliseconds` as a person reads it: `85ms`, `1.2s` or
/// `3m04s`, in the terminal and in a pull request's comment alike.
#[must_use]
pub fn duration(milliseconds: u64) -> String {
    if milliseconds < 1_000 {
        return format!("{milliseconds}ms");
    }
    if milliseconds < 60_000 {
        return format!("{:.1}s", milliseconds as f64 / 1_000.0);
    }
    let seconds = milliseconds / 1_000;
    format!("{}m{:02}s", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_as_a_sentence_and_none_is_a_word() {
        assert_eq!(names(Vec::<String>::new()), "none");
        assert_eq!(names(["cargo"]), "cargo");
        assert_eq!(names(["cargo", "uv"]), "cargo and uv");
        assert_eq!(names(["a", "b", "c"]), "a, b and c");
    }

    #[test]
    fn a_duration_is_written_in_the_unit_that_reads_best() {
        assert_eq!(duration(85), "85ms");
        assert_eq!(duration(1_234), "1.2s");
        assert_eq!(duration(184_000), "3m04s");
    }

    #[test]
    fn one_is_singular_and_every_other_number_plural() {
        assert_eq!(count(1, "problem", "problems"), "1 problem");
        assert_eq!(count(0, "problem", "problems"), "0 problems");
        assert_eq!(count(2, "task", "tasks"), "2 tasks");
    }
}
