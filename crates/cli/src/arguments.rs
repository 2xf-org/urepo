//! The words that follow `urepo`.

use crate::failure::Failure;

/// The command and the options that a person typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Arguments {
    /// The command, such as `run`, or `None` when there is none.
    pub(crate) command: Option<String>,
    /// The words after the command that are not options.
    pub(crate) words: Vec<String>,
    /// `--json`.
    pub(crate) json: bool,
    /// `--dry-run`.
    pub(crate) dry_run: bool,
    /// `-h` or `--help`.
    pub(crate) help: bool,
    /// `--version`.
    pub(crate) version: bool,
    /// `--watch`.
    pub(crate) watch: bool,
    /// `--all`.
    pub(crate) all: bool,
    /// The word after `--commit`.
    pub(crate) commit: Option<String>,
    /// The words after `--`, for the command of a task.
    pub(crate) passed: Vec<String>,
}

/// Reads `words`.
///
/// # Errors
///
/// When a word starts with `-` and is no option.
pub(crate) fn parse(words: &[String]) -> Result<Arguments, Failure> {
    let mut arguments = Arguments::default();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--json" => arguments.json = true,
            "--dry-run" => arguments.dry_run = true,
            "-h" | "--help" => arguments.help = true,
            "--version" => arguments.version = true,
            "--watch" => arguments.watch = true,
            "--all" => arguments.all = true,
            "--commit" => {
                let Some(commit) = words.next() else {
                    return Err(Failure::usage(
                        "--commit needs a commit\n  fix: urepo deploy a@prod --commit 8d2c7f0",
                    ));
                };
                arguments.commit = Some(commit.clone());
            }
            "--" => {
                arguments.passed = words.by_ref().cloned().collect();
            }
            option if option.starts_with('-') => {
                return Err(Failure::usage(format!(
                    "{option} is not an option\n  fix: urepo help"
                )));
            }
            word if arguments.command.is_none() => arguments.command = Some(word.to_owned()),
            word => arguments.words.push(word.to_owned()),
        }
    }
    Ok(arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<Arguments, Failure> {
        parse(
            &words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<String>>(),
        )
    }

    #[test]
    fn options_go_anywhere_and_words_after_two_dashes_pass_through() {
        let arguments = parsed(&["run", "test", "--dry-run", "a:test", "--", "-k", "tax"]).unwrap();
        assert_eq!(arguments.command.as_deref(), Some("run"));
        assert_eq!(arguments.words, ["test", "a:test"]);
        assert!(arguments.dry_run);
        assert_eq!(arguments.passed, ["-k", "tax"]);
    }

    #[test]
    fn commit_takes_the_next_word() {
        let arguments = parsed(&["deploy", "a@prod", "--commit", "8d2c7f0"]).unwrap();
        assert_eq!(arguments.words, ["a@prod"]);
        assert_eq!(arguments.commit.as_deref(), Some("8d2c7f0"));
        assert!(parsed(&["deploy", "a@prod", "--commit"]).is_err());
    }

    #[test]
    fn an_unknown_option_is_refused() {
        assert_eq!(
            parsed(&["run", "--fast"]).unwrap_err().message,
            "--fast is not an option\n  fix: urepo help"
        );
    }
}
