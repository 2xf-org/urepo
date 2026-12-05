//! A run's progress on standard error: prefixed lines on a terminal, and
//! whole lines per task in a log.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::io::{self, IsTerminal as _, Write as _};
use std::sync::{Mutex, MutexGuard};

use urepo_old_core::ci;
use urepo_old_core::key::Key;
use urepo_old_core::model::{TaskAddress, words};
use urepo_old_core::run::{RunObserver, TaskReport};
use urepo_sys::{Lines, Stream, Sys};

/// Where prefixed output lines are written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
    /// Standard error, leaving standard output for a JSON view.
    Stderr,
}

/// Buffers incomplete lines per key and writes each complete line after
/// `<key> | `.
pub(crate) struct LineWriter<K> {
    destination: Destination,
    unfinished: Mutex<BTreeMap<K, Lines>>,
}

impl<K: Clone + Display + Ord> LineWriter<K> {
    /// A line writer sending lines to `destination`.
    pub(crate) const fn new(destination: Destination) -> Self {
        Self {
            destination,
            unfinished: Mutex::new(BTreeMap::new()),
        }
    }

    /// Buffers `bytes` for `key` and writes every completed line.
    pub(crate) fn push(&self, key: &K, bytes: &[u8]) {
        let whole = self.lock().entry(key.clone()).or_default().push(bytes);
        let taken: Vec<&[u8]> = Lines::split(&whole).collect();
        self.write(key, &taken);
    }

    /// Writes any trailing bytes each key ended without a line break.
    pub(crate) fn finish(&self) {
        let unfinished = std::mem::take(&mut *self.lock());
        for (key, mut lines) in unfinished {
            let rest = lines.rest();
            if !rest.is_empty() {
                self.write(&key, &[&rest]);
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<K, Lines>> {
        self.unfinished
            .lock()
            .expect("the lock is held only to move bytes, which cannot panic")
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the command writes its own standard streams, the one exception to the seam"
    )]
    fn write(&self, key: &K, lines: &[&[u8]]) {
        if lines.is_empty() {
            return;
        }
        let mut text = Vec::new();
        for line in lines {
            text.extend_from_slice(format!("{key} | ").as_bytes());
            text.extend_from_slice(line);
            text.push(b'\n');
        }
        let _ = match self.destination {
            Destination::Stderr => io::stderr().lock().write_all(&text),
        };
    }
}

/// How a run's progress is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// A person watches standard output and standard error: every line a
    /// task writes, as it writes it, after its address and ` | `, and a line
    /// as each task ends.
    Terminal,
    /// A log, a pipe or a file: a line as each task starts, and as it ends
    /// a line followed by every line the task wrote, each after its address
    /// and ` | `, so that tasks that run together do not mix their lines.
    Log,
    /// The log of a GitHub Actions job: as [`Shown::Log`], with each task's
    /// output folded in a group whose title is the task's end line.
    Actions,
}

impl Shown {
    /// What a log shows when `task` ends: `line`, then the `output` it
    /// wrote.
    fn ended(self, task: &TaskAddress, line: &str, output: &[u8]) -> String {
        let text = String::from_utf8_lossy(output);
        let mut block = String::new();
        match self {
            Self::Actions if !text.trim().is_empty() => {
                block.push_str(&format!("::group::{line}\n{text}"));
                if !text.ends_with('\n') {
                    block.push('\n');
                }
                block.push_str("::endgroup::\n");
            }
            Self::Terminal | Self::Log | Self::Actions => {
                block.push_str(line);
                block.push('\n');
                if self == Self::Log {
                    for written in text.lines() {
                        block.push_str(&format!("{task} | {written}\n"));
                    }
                }
            }
        }
        block
    }
}

/// Follows a run on standard error, so that standard output keeps the view,
/// and with `--json` holds only that document. It shows the run as
/// [`Shown`] says: as it happens on a terminal, and in whole lines per task
/// in a log, where tasks that run together would otherwise mix their lines.
pub(crate) struct Progress {
    shown: Shown,
    lines: LineWriter<TaskAddress>,
    /// The output of each task that started and has not ended, in a log.
    captured: Mutex<BTreeMap<TaskAddress, Vec<u8>>>,
}

impl Progress {
    /// A follower that writes on standard error, for a terminal when
    /// standard output and standard error are both one, and for a log
    /// otherwise, folded when `sys` is a job of GitHub Actions.
    pub(crate) fn new(sys: &dyn Sys) -> Self {
        let shown = if on_terminals() {
            Shown::Terminal
        } else if ci::running(sys) {
            Shown::Actions
        } else {
            Shown::Log
        };
        Self {
            shown,
            lines: LineWriter::new(Destination::Stderr),
            captured: Mutex::new(BTreeMap::new()),
        }
    }

    /// Whether a person just read every settled line where the view will be
    /// printed: standard output and standard error are both a terminal. In a
    /// log, which is not, the view repeats everything.
    pub(crate) fn shown_on_the_terminal(&self) -> bool {
        self.shown == Shown::Terminal
    }

    /// Writes what the run left unwritten: on a terminal, the line each task
    /// ended without a line break; in a log, each task that started and
    /// never ended, such as one a signal stopped, with its output.
    pub(crate) fn finish(&self) {
        if self.shown == Shown::Terminal {
            self.lines.finish();
            return;
        }
        let unfinished = std::mem::take(&mut *self.captured());
        for (task, output) in unfinished {
            let line = format!("{task}  did not finish");
            write_stderr(&self.shown.ended(&task, &line, &output));
        }
    }

    fn captured(&self) -> MutexGuard<'_, BTreeMap<TaskAddress, Vec<u8>>> {
        self.captured
            .lock()
            .expect("the lock is held only to move bytes, which cannot panic")
    }
}

impl RunObserver for Progress {
    fn confirm(&self, task: &TaskAddress, text: &str) {
        write_stderr(&format!("{task}: {text}\n"));
    }

    fn started(&self, task: &TaskAddress, _key: &Key) {
        if self.shown != Shown::Terminal {
            self.captured().insert(task.clone(), Vec::new());
            write_stderr(&format!("{task}  started\n"));
        }
    }

    fn output(&self, task: &TaskAddress, _stream: Stream, bytes: &[u8]) {
        match self.shown {
            Shown::Terminal => self.lines.push(task, bytes),
            Shown::Log | Shown::Actions => self
                .captured()
                .entry(task.clone())
                .or_default()
                .extend_from_slice(bytes),
        }
    }

    fn settled(&self, report: &TaskReport) {
        let mut line = format!("{}  {}", report.task, report.state);
        if let Some(milliseconds) = report.milliseconds {
            line.push_str("  ");
            line.push_str(&words::duration(milliseconds));
        }
        let output = self.captured().remove(&report.task).unwrap_or_default();
        write_stderr(&self.shown.ended(&report.task, &line, &output));
    }
}

/// Whether standard output and standard error are both a terminal.
#[expect(
    clippy::disallowed_methods,
    reason = "the command asks whether its streams are terminals, the one exception to the seam"
)]
fn on_terminals() -> bool {
    io::stdout().is_terminal() && io::stderr().is_terminal()
}

/// Writes `text` on standard error in one call, so that lines of tasks that
/// end together do not mix.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
fn write_stderr(text: &str) {
    let _ = io::stderr().lock().write_all(text.as_bytes());
}

/// Prints what went wrong reading the remote store as warnings on standard
/// error; each such lookup counted as a miss.
#[expect(
    clippy::disallowed_methods,
    reason = "the command writes its own standard streams, the one exception to the seam"
)]
pub(crate) fn warn(problems: &[String]) {
    let mut stderr = io::stderr().lock();
    for problem in problems {
        let _ = writeln!(stderr, "warning: {problem}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> TaskAddress {
        "hub:build".parse().expect("an address")
    }

    #[test]
    fn a_log_shows_each_task_output_after_its_end_line() {
        assert_eq!(
            Shown::Log.ended(&task(), "hub:build  failed  1.2s", b"one\ntwo\n"),
            "hub:build  failed  1.2s\nhub:build | one\nhub:build | two\n"
        );
        assert_eq!(
            Shown::Log.ended(&task(), "hub:build  current", b""),
            "hub:build  current\n"
        );
    }

    #[test]
    fn github_actions_folds_each_task_output_under_its_end_line() {
        assert_eq!(
            Shown::Actions.ended(&task(), "hub:build  ran  1.2s", b"one\ntwo"),
            "::group::hub:build  ran  1.2s\none\ntwo\n::endgroup::\n"
        );
        assert_eq!(
            Shown::Actions.ended(&task(), "hub:build  failed  1.2s", b""),
            "hub:build  failed  1.2s\n"
        );
    }
}
