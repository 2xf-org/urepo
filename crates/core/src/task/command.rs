//! The command lines of a task as they run.

use urepo_api::Task;
use urepo_sys::Command;

/// Where a command of a language puts the words after `--`.
const PASSED: &str = "{passed}";

/// The command lines of `task`, with the words `passed` after `--`, each
/// quoted for the shell as one argument. A line that holds `{passed}` gets
/// them there, so a language says where they go, such as after the `--` of
/// an npm script. With no such place, they end the last line. With no
/// words, each `{passed}` goes away.
#[must_use]
pub(crate) fn lines(task: &Task, passed: &[String]) -> Vec<String> {
    let words: Vec<String> = passed.iter().map(|word| Command::quote(word)).collect();
    let words = words.join(" ");
    let mut lines = task.run.clone();
    if lines.iter().any(|line| line.contains(PASSED)) {
        for line in &mut lines {
            *line = line.replace(PASSED, &words).trim_end().to_owned();
        }
    } else if !words.is_empty()
        && let Some(last) = lines.last_mut()
    {
        last.push(' ');
        last.push_str(&words);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_after_two_dashes_end_the_last_line() {
        let task = Task::new(
            "test",
            vec!["uv sync".to_owned(), "pytest".to_owned()],
            "python",
        );
        assert_eq!(lines(&task, &[]), ["uv sync", "pytest"]);
        assert_eq!(
            lines(&task, &["-k".to_owned(), "tax rate".to_owned()]),
            ["uv sync", "pytest '-k' 'tax rate'"]
        );
    }

    #[test]
    fn the_words_after_two_dashes_go_where_the_language_says() {
        let task = Task::new(
            "test",
            vec!["if cargo test -p c -- {passed}; then :; else exit 1; fi".to_owned()],
            "rust",
        );
        assert_eq!(
            lines(&task, &["my_test".to_owned(), "$(rm -rf /)".to_owned()]),
            ["if cargo test -p c -- 'my_test' '$(rm -rf /)'; then :; else exit 1; fi"]
        );
        let npm = Task::new("test", vec!["npm run test -- {passed}".to_owned()], "js");
        assert_eq!(lines(&npm, &[]), ["npm run test --"]);
        assert_eq!(
            lines(&npm, &["--grep".to_owned(), "foo".to_owned()]),
            ["npm run test -- '--grep' 'foo'"]
        );
    }
}
