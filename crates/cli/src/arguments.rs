//! The words that follow `urepo`.

use std::collections::BTreeMap;

use crate::command::Command;
use crate::failure::Failure;

/// The options that every command takes.
const GLOBAL: [&str; 3] = ["-h", "--help", "--version"];

/// The options that do not go together, with the option to keep.
const APART: [(&str, &str); 1] = [("--watch", "--dry-run")];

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

    /// Refuses each option that `command` does not take, two options that
    /// do not go together, and words for a command that takes none.
    ///
    /// # Errors
    ///
    /// The first option that `command` does not take, the first pair of
    /// options that do not go together, or the words.
    pub(crate) fn only(&self, command: &Command) -> Result<(), Failure> {
        let name = command.name;
        let wrong = self.options.iter().find(|option| {
            !GLOBAL.contains(&option.as_str())
                && !command.options.iter().any(|known| known.name == *option)
        });
        if let Some(option) = wrong {
            return Err(Failure::usage(format!(
                "{option} is not an option of urepo {name}\n  fix: urepo {name} --help"
            )));
        }
        if let Some((first, second)) = APART
            .iter()
            .find(|(first, second)| self.has(first) && self.has(second))
        {
            return Err(Failure::usage(format!(
                "{first} and {second} do not go together\n  fix: urepo {name} {second}"
            )));
        }
        let takes_no_words = command
            .help
            .contains(&format!("Usage: urepo {name} [options]"));
        if takes_no_words && !self.words.is_empty() {
            return Err(Failure::usage(format!(
                "urepo {name} takes no words, and {} is one\n  fix: urepo {name}",
                self.words[0]
            )));
        }
        Ok(())
    }
}

/// Reads `words`, with the options of `commands`.
///
/// # Errors
///
/// When a word starts with `-` and is no option of any command, when an
/// option that takes a value has none, and when such an option is given
/// two times.
pub(crate) fn parse(words: &[String], commands: &[&Command]) -> Result<Arguments, Failure> {
    let option = |name: &str| {
        commands
            .iter()
            .flat_map(|command| command.options.iter())
            .find(|option| option.name == name)
    };
    let mut arguments = Arguments::default();
    let mut words = words.iter().peekable();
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
        let command = arguments
            .command
            .as_deref()
            .filter(|name| commands.iter().any(|command| command.name == *name));
        let Some(found) = option(word).filter(|_| !GLOBAL.contains(&word.as_str())) else {
            if GLOBAL.contains(&word.as_str()) {
                arguments.options.push(word.clone());
                continue;
            }
            return Err(Failure::usage(match command {
                Some(name) => {
                    format!("{word} is not an option of urepo {name}\n  fix: urepo {name} --help")
                }
                None => format!("{word} is not an option\n  fix: urepo help"),
            }));
        };
        if found.takes_value && arguments.values.contains_key(word) {
            return Err(Failure::usage(format!(
                "{word} is given two times\n  fix: give {word} one time"
            )));
        }
        arguments.options.push(word.clone());
        if found.takes_value {
            let Some(value) = words.next_if(|value| !value.starts_with('-')) else {
                return Err(Failure::usage(format!(
                    "{word} needs a value\n  fix: urepo {} --help",
                    command.unwrap_or("help")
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
    fn an_unknown_option_is_refused_with_the_help_of_its_command() {
        assert_eq!(
            parsed(&["run", "--fast"]).unwrap_err().message,
            "--fast is not an option of urepo run\n  fix: urepo run --help"
        );
        assert_eq!(
            parsed(&["--fast"]).unwrap_err().message,
            "--fast is not an option\n  fix: urepo help"
        );
    }

    #[test]
    fn an_option_never_takes_the_next_option_as_its_value() {
        assert_eq!(
            parsed(&["deploy", "a@prod", "--force", "--approve"])
                .unwrap_err()
                .message,
            "--force needs a value\n  fix: urepo deploy --help"
        );
        assert_eq!(
            parsed(&[
                "deploy", "a@prod", "--commit", "8d2c7f0", "--commit", "3e1f0c2"
            ])
            .unwrap_err()
            .message,
            "--commit is given two times\n  fix: give --commit one time"
        );
    }

    #[test]
    fn options_apart_and_words_of_a_command_that_takes_none_are_refused() {
        let command = |name: &str| {
            COMMANDS
                .iter()
                .find(|command| command.name == name)
                .unwrap()
        };
        let arguments = parsed(&["run", "--watch", "--dry-run"]).unwrap();
        assert_eq!(
            arguments.only(command("run")).unwrap_err().message,
            "--watch and --dry-run do not go together\n  fix: urepo run --dry-run"
        );
        let arguments = parsed(&["init", "x"]).unwrap();
        assert_eq!(
            arguments.only(command("init")).unwrap_err().message,
            "urepo init takes no words, and x is one\n  fix: urepo init"
        );
    }
}
