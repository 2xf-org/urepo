//! Prefixed line-buffered streaming for running tasks and followed stacks.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::io::{self, IsTerminal as _, Write as _};
use std::sync::{Mutex, MutexGuard};

use urepo_core::model::{TaskAddress, words};
use urepo_core::run::{RunObserver, TaskReport, TaskState};
use urepo_sys::{Lines, Stream};

use crate::context::Context;

/// Where prefixed output lines are written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
    /// Standard output.
    Stdout,
    /// Standard error, leaving standard output for a JSON view.
    Stderr,
    /// Discards every line without locking or buffering.
    Silent,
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
        if self.destination == Destination::Silent {
            return;
        }
        let whole = self.lock().entry(key.clone()).or_default().push(bytes);
        let taken: Vec<&[u8]> = Lines::split(&whole).collect();
        self.write(key, &taken);
    }

    /// Writes any trailing bytes each key ended without a line break.
    pub(crate) fn finish(&self) {
        if self.destination == Destination::Silent {
            return;
        }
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
        if self.destination == Destination::Silent || lines.is_empty() {
            return;
        }
        let mut text = Vec::new();
        for line in lines {
            text.extend_from_slice(format!("{key} | ").as_bytes());
            text.extend_from_slice(line);
            text.push(b'\n');
        }
        let _ = match self.destination {
            Destination::Stdout => io::stdout().lock().write_all(&text),
            Destination::Stderr => io::stderr().lock().write_all(&text),
            Destination::Silent => Ok(()),
        };
    }
}

/// Follows a run on standard error, so that standard output keeps the view,
/// and with `--json` holds only that document.
///
/// Each line a task writes follows its address and ` | `, as the stack
/// follower prefixes its project. With `--quiet` only failures are shown.
pub(crate) struct Progress {
    quiet: bool,
    lines: LineWriter<TaskAddress>,
}

impl Progress {
    /// A follower that honors the flags of `context`.
    pub(crate) const fn new(context: &Context<'_>) -> Self {
        let quiet = context.flags().quiet;
        let destination = if quiet {
            Destination::Silent
        } else {
            Destination::Stderr
        };
        Self {
            quiet,
            lines: LineWriter::new(destination),
        }
    }

    /// Whether a person just read every settled line where the view will be
    /// printed: the lines were not hidden by `--quiet`, and standard output
    /// and standard error are both a terminal. In a log, which is not, the
    /// view repeats everything.
    #[expect(
        clippy::disallowed_methods,
        reason = "the command asks whether its streams are terminals, the one exception to the seam"
    )]
    pub(crate) fn shown_on_the_terminal(&self) -> bool {
        !self.quiet && io::stdout().is_terminal() && io::stderr().is_terminal()
    }

    /// Writes the line each task ended without a line break.
    pub(crate) fn finish(&self) {
        self.lines.finish();
    }
}

impl RunObserver for Progress {
    #[expect(
        clippy::disallowed_methods,
        reason = "the command writes its own standard streams, the one exception to the seam"
    )]
    fn confirm(&self, task: &TaskAddress, text: &str) {
        let _ = writeln!(io::stderr().lock(), "{task}: {text}");
    }

    fn output(&self, task: &TaskAddress, _stream: Stream, bytes: &[u8]) {
        self.lines.push(task, bytes);
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the command writes its own standard streams, the one exception to the seam"
    )]
    fn settled(&self, report: &TaskReport) {
        let failed = matches!(report.state, TaskState::Failed | TaskState::Blocked);
        if self.quiet && !failed {
            return;
        }
        let mut line = format!("{}  {}", report.task, report.state);
        if let Some(milliseconds) = report.milliseconds {
            line.push_str("  ");
            line.push_str(&words::duration(milliseconds));
        }
        let _ = writeln!(io::stderr().lock(), "{line}");
    }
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
