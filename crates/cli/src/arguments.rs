//! The words that follow `urepo`.

use std::collections::BTreeMap;

use crate::command::Command;
use crate::failure::Failure;

/// The options that every command takes.
const GLOBAL: [&str; 3] = ["-h", "--help", "--version"];

/// The command and the options that a person typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Arguments {
    /// The command, such as `run`, or `None` when there is none.
    pub(crate) command: Option<String>,
    /// The words after the command that are not options.
    pub(crate) words: Vec<String>,
    /// Each option that was given, as it was written, such as `--json`.
    pub(crate) options: Vec<String>,
    /// The value of each option that takes one, such as the commit of
    /// `--commit`.
    pub(crate) values: BTreeMap<String, String>,
    /// The words after `--`, for the command of a task.
    pub(crate) passed: Vec<String>,
}

impl Arguments {
    /// Whether the option `name` was given.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.options.iter().any(|option| option == name)
    }

    /// The value of the option `name`.
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// `-h` or `--help`.
    pub(crate) fn help(&self) -> bool {
        self.has("-h") || self.has("--help")
    }

    /// `--json`.
    pub(crate) fn json(&self) -> bool {
        self.has("--json")
    }

    /// `--dry-run`.
    pub(crate) fn dry_run(&self) -> bool {
        self.has("--dry-run")
    }

    /// Refuses each option that `command` does not take.
    ///
    /// # Errors
    ///
    /// The first option that `command` does not take.
    pub(crate) fn only(&self, command: &Command) -> Result<(), Failure> {
        let wrong = self.options.iter().find(|option| {
            !GLOBAL.contains(&option.as_str())
                && !command.options.iter().any(|known| known.name == *option)
        });
        match wrong {
            Some(option) => Err(Failure::usage(format!(
                "{option} is not an option of urepo {name}\n  fix: urepo {name} --help",
                name = command.name
            ))),
            None => Ok(()),
        }
    }
}

/// Reads `words`, with the options of `commands`.
///
/// # Errors
///
/// When a word starts with `-` and is no option of any command, and when an
/// option that takes a value has none.
pub(crate) fn parse(words: &[String], commands: &[&Command]) -> Result<Arguments, Failure> {
    let option = |name: &str| {
        commands
            .iter()
            .flat_map(|command| command.options.iter())
            .find(|option| option.name == name)
    };
    let mut arguments = Arguments::default();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            arguments.options.push(word.clone());
            arguments.passed = words.by_ref().cloned().collect();
            continue;
        }
        if !word.starts_with('-') {
            if arguments.command.is_none() {
                arguments.command = Some(word.clone());
            } else {
                arguments.words.push(word.clone());
            }
            continue;
        }
        let Some(found) = option(word).filter(|_| !GLOBAL.contains(&word.as_str())) else {
            if GLOBAL.contains(&word.as_str()) {
                arguments.options.push(word.clone());
                continue;
            }
            return Err(Failure::usage(format!(
                "{word} is not an option\n  fix: urepo help"
            )));
        };
        arguments.options.push(word.clone());
        if found.takes_value {
            let Some(value) = words.next() else {
                return Err(Failure::usage(format!(
                    "{word} needs a value\n  fix: urepo {} --help",
                    arguments.command.as_deref().unwrap_or("help")
                )));
            };
            arguments.values.insert(word.clone(), value.clone());
        }
    }
    Ok(arguments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::COMMANDS;

    fn parsed(words: &[&str]) -> Result<Arguments, Failure> {
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        parse(&words, &COMMANDS)
    }

    #[test]
    fn options_go_anywhere_and_words_after_two_dashes_pass_through() {
        let arguments = parsed(&["run", "test", "--dry-run", "a:test", "--", "-k", "tax"]).unwrap();
        assert_eq!(arguments.command.as_deref(), Some("run"));
        assert_eq!(arguments.words, ["test", "a:test"]);
        assert!(arguments.dry_run());
        assert_eq!(arguments.passed, ["-k", "tax"]);
    }

    #[test]
    fn an_option_with_a_value_takes_the_next_word() {
        let arguments = parsed(&["deploy", "a@prod", "--commit", "8d2c7f0"]).unwrap();
        assert_eq!(arguments.words, ["a@prod"]);
        assert_eq!(arguments.value("--commit"), Some("8d2c7f0"));
        let arguments = parsed(&["deploy", "a@prod", "--force", "a hotfix", "--approve"]).unwrap();
        assert_eq!(arguments.value("--force"), Some("a hotfix"));
        assert!(arguments.has("--approve"));
        assert_eq!(
            parsed(&["deploy", "a@prod", "--commit"])
                .unwrap_err()
                .message,
            "--commit needs a value\n  fix: urepo deploy --help"
        );
    }

    #[test]
    fn an_option_that_a_command_does_not_take_is_refused() {
        let deploy = COMMANDS
            .iter()
            .find(|command| command.name == "deploy")
            .unwrap();
        let arguments = parsed(&["deploy", "c@qa", "--all"]).unwrap();
        assert_eq!(
            arguments.only(deploy).unwrap_err().message,
            "--all is not an option of urepo deploy\n  fix: urepo deploy --help"
        );
        let arguments = parsed(&["deploy", "c@qa", "--dry-run", "--help"]).unwrap();
        assert!(arguments.only(deploy).is_ok());
    }

    #[test]
    fn an_unknown_option_is_refused() {
        assert_eq!(
            parsed(&["run", "--fast"]).unwrap_err().message,
            "--fast is not an option\n  fix: urepo help"
        );
    }
}
