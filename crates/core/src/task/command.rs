//! The command lines of a task as they run.

use urepo_api::Task;
use urepo_sys::Command;

/// The command lines of `task`, with the words `passed` after `--` added to
/// its last line, each quoted for the shell.
#[must_use]
pub(crate) fn lines(task: &Task, passed: &[String]) -> Vec<String> {
    let mut lines = task.run.clone();
    if !passed.is_empty()
        && let Some(last) = lines.last_mut()
    {
        for word in passed {
            last.push(' ');
            last.push_str(&Command::quote(word));
        }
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
}
