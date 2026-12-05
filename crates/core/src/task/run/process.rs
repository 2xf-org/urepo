//! The processes of a task: its command lines, one after another, run
//! again on a failure as `retries` says, and the log of each.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use urepo_sys::{Command, Sys};

use crate::hash;

/// How many lines of the output of a failed task a run shows.
const TAIL: usize = 10;

/// What stands in the output of a task for the value of a secret.
const HIDDEN: &str = "***";

/// How a command that ran ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ended {
    /// Whether it passed.
    pub(crate) passed: bool,
    /// Everything that it printed.
    pub(crate) output: String,
    /// How long it ran, with each retry.
    pub(crate) time: Duration,
    /// The retry that passed, from 1, or `None` when the first run passed or
    /// none did.
    pub(crate) retry: Option<u32>,
}

impl Ended {
    /// A command that did not start, with why.
    pub(crate) fn not_started(output: String) -> Self {
        Self {
            passed: false,
            output,
            time: Duration::ZERO,
            retry: None,
        }
    }

    /// The same, with each of `secrets`, the values of the variables in
    /// `secrets` of the task, as `***` in its output.
    pub(crate) fn hiding(mut self, secrets: &[&str]) -> Self {
        let mut secrets: Vec<&str> = secrets
            .iter()
            .copied()
            .filter(|secret| !secret.is_empty())
            .collect();
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        for secret in secrets {
            self.output = self.output.replace(secret, HIDDEN);
        }
        self
    }

    /// The last lines of the output that are not empty, each with its line
    /// break, which a run shows for a task that failed.
    pub(crate) fn tail(&self) -> String {
        let lines: Vec<&str> = self
            .output
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        lines[lines.len().saturating_sub(TAIL)..]
            .iter()
            .map(|line| format!("{line}\n"))
            .collect()
    }
}

/// Runs `lines` in `folder` with `variables`, and runs them again when they
/// fail, at most `retries` times.
pub(crate) async fn run(
    sys: &dyn Sys,
    lines: &[String],
    folder: &Path,
    variables: &BTreeMap<String, String>,
    retries: u32,
) -> Ended {
    let start = sys.now();
    let mut output = String::new();
    for attempt in 0..=retries {
        let (passed, printed) = once(sys, lines, folder, variables).await;
        output.push_str(&printed);
        if passed {
            return Ended {
                passed,
                output,
                time: sys.now().duration_since(start),
                retry: (attempt > 0).then_some(attempt),
            };
        }
    }
    Ended {
        passed: false,
        output,
        time: sys.now().duration_since(start),
        retry: None,
    }
}

/// Runs `lines` one after another in `folder`, and stops at the first that
/// fails. It says whether all passed, and what they printed.
async fn once(
    sys: &dyn Sys,
    lines: &[String],
    folder: &Path,
    variables: &BTreeMap<String, String>,
) -> (bool, String) {
    let mut output = Vec::new();
    for line in lines {
        let mut command = Command::shell(line, folder.to_path_buf());
        command.variables.clone_from(variables);
        let ended = match sys.spawn(command) {
            Ok(mut child) => child.finish().await,
            Err(error) => Err(error),
        };
        match ended {
            Ok(ended) => {
                let printed = ended.interleaved();
                let failed = !ended.exit.success();
                if failed && printed.iter().all(u8::is_ascii_whitespace) {
                    output.extend(format!("`{line}` {}\n", ended.exit).into_bytes());
                }
                output.extend(printed);
                if failed {
                    return (false, String::from_utf8_lossy(&output).into_owned());
                }
            }
            Err(error) => {
                output.extend(format!("{error}\n").into_bytes());
                return (false, String::from_utf8_lossy(&output).into_owned());
            }
        }
    }
    (true, String::from_utf8_lossy(&output).into_owned())
}

/// The logs of the tasks of one checkout, in a folder of `~/.urepo`: the
/// whole output of the last run of each task.
pub(crate) struct Logs<'logs> {
    sys: &'logs dyn Sys,
    folder: PathBuf,
}

impl<'logs> Logs<'logs> {
    /// The logs of the checkout at `root`, kept below `home`.
    pub(crate) fn new(sys: &'logs dyn Sys, home: &Path, root: &Path) -> Self {
        let checkout = hash::bytes(root.as_os_str().as_encoded_bytes());
        Self {
            sys,
            folder: home.join("logs").join(&checkout[..16.min(checkout.len())]),
        }
    }

    /// The log of `row`, such as `a:test` or `a:test 1/2`.
    pub(crate) fn path(&self, row: &str) -> PathBuf {
        self.folder.join(format!("{}.log", file_name(row)))
    }

    /// Keeps `output` as the log of `row`, with no terminal codes, in a
    /// folder that only its owner can open. A log that cannot be written
    /// never fails a run.
    pub(crate) fn keep(&self, row: &str, output: &str) {
        if self.sys.create_private_folder(&self.folder).is_ok() {
            let _ = urepo_sys::replace(self.sys, &self.path(row), plain(output).as_bytes());
        }
    }
}

/// `text` with no terminal codes, such as the codes of colours: each
/// sequence that starts with the escape character.
#[must_use]
pub fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            plain.push(character);
            continue;
        }
        match characters.next() {
            Some('[') => {
                for code in characters.by_ref() {
                    if ('@'..='~').contains(&code) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(code) = characters.next() {
                    if code == '\u{7}' {
                        break;
                    }
                    if code == '\u{1b}' && characters.peek() == Some(&'\\') {
                        characters.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    plain
}

/// `row` as the name of a file: each character that is not a letter, a
/// digit, `-`, or `_` becomes `%` and its bytes in hex, so `a:test 1/2` is
/// `a%3Atest%201%2F2`, and no name is `..`.
fn file_name(row: &str) -> String {
    let mut name = String::new();
    for character in row.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
            name.push(character);
        } else {
            let mut bytes = [0; 4];
            for byte in character.encode_utf8(&mut bytes).bytes() {
                name.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::{self, Behaviour};

    use super::*;

    #[test]
    fn the_name_of_a_log_is_a_safe_file_name() {
        assert_eq!(file_name("a:test 1/2"), "a%3Atest%201%2F2");
        assert_eq!(file_name("../x:.."), "%2E%2E%2Fx%3A%2E%2E");
    }

    #[test]
    fn a_task_that_fails_runs_again_and_says_which_retry_passed() {
        sim::check(|world| {
            let runs = std::sync::Arc::new(std::sync::Mutex::new(0));
            let counted = std::sync::Arc::clone(&runs);
            world.process(move |_| {
                let mut runs = counted.lock().unwrap();
                *runs += 1;
                Some(if *runs < 3 {
                    Behaviour::exit(1).stdout(format!("flake {runs}\n"))
                } else {
                    Behaviour::exit(0)
                })
            });
            let ended = world
                .run(async |sys| {
                    run(
                        sys,
                        &["pytest".to_owned()],
                        Path::new("/"),
                        &BTreeMap::new(),
                        3,
                    )
                    .await
                })
                .finished()
                .unwrap();
            assert!(ended.passed);
            assert_eq!(ended.retry, Some(2));
            assert_eq!(ended.output, "flake 1\nflake 2\n");
            let failed = world
                .run(async |sys| {
                    run(
                        sys,
                        &["pytest".to_owned()],
                        Path::new("/"),
                        &BTreeMap::new(),
                        0,
                    )
                    .await
                })
                .finished()
                .unwrap();
            assert!(failed.passed, "the third run and later pass");
        });
    }

    #[test]
    fn terminal_codes_go_away_and_secrets_are_hidden() {
        assert_eq!(
            plain("\u{1b}[31mFAILED\u{1b}[0m x \u{1b}]8;;http://a\u{7}link\u{1b}]8;;\u{1b}\\"),
            "FAILED x link"
        );
        let ended =
            Ended::not_started("token=abc123 and abc\n".to_owned()).hiding(&["abc", "abc123", ""]);
        assert_eq!(ended.output, "token=*** and ***\n");
    }

    #[test]
    fn a_failed_task_shows_the_end_of_its_output() {
        let ended = Ended {
            passed: false,
            output: (1..=12).map(|line| format!("line {line}\n\n")).collect(),
            time: Duration::ZERO,
            retry: None,
        };
        assert_eq!(ended.tail().lines().count(), TAIL);
        assert!(ended.tail().starts_with("line 3"));
    }
}
