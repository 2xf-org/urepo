//! Collects what the scheduler reports into the document.

use std::collections::BTreeMap;
use std::str::Chars;
use std::sync::{Mutex, MutexGuard};

use urepo_core::key::Key;
use urepo_core::model::TaskAddress;
use urepo_core::run::{RunObserver, TaskReport, TaskState};
use urepo_sys::{Lines, Stream};

use crate::panes::Document;

/// The most lines a task keeps; older ones are dropped.
const MOST_LINES: usize = 2_000;

/// The document, and the observer that fills it while a run goes on.
///
/// The observer's methods run inside the run's future, and the views read
/// the document from the one task that polls that future or, in `urepo ui`,
/// from the thread that serves a request. Each use holds the lock only to
/// change or read plain data and calls nothing else while holding it, so
/// two uses cannot wait for each other: it cannot deadlock.
pub(crate) struct Recorder {
    inner: Mutex<Inner>,
}

/// Lock-protected document state and partial line buffers per running task.
struct Inner {
    document: Document,
    /// The bytes each task wrote after its last line ending.
    unfinished: BTreeMap<TaskAddress, Lines>,
}

impl Recorder {
    /// A recorder that starts from `document`.
    pub(crate) const fn new(document: Document) -> Self {
        Self {
            inner: Mutex::new(Inner {
                document,
                unfinished: BTreeMap::new(),
            }),
        }
    }

    /// Reads or changes the document.
    pub(crate) fn with<T>(&self, use_document: impl FnOnce(&mut Document) -> T) -> T {
        use_document(&mut self.lock().document)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .expect("the lock is held only to move plain data, which cannot panic")
    }
}

impl Inner {
    /// Adds `lines` to the output of `task`.
    fn write(&mut self, task: &TaskAddress, lines: &[&[u8]]) {
        let Some(row) = self.document.row_mut(task) else {
            return;
        };
        row.output.extend(lines.iter().map(|line| clean(line)));
        if row.output.len() > MOST_LINES {
            let excess = row.output.len() - MOST_LINES;
            row.output.drain(..excess);
        }
    }
}

impl RunObserver for Recorder {
    fn started(&self, task: &TaskAddress, _key: &Key) {
        let mut inner = self.lock();
        inner.unfinished.remove(task);
        if let Some(row) = inner.document.row_mut(task) {
            row.running = true;
            row.keep_failure = false;
            row.output.clear();
        }
    }

    fn output(&self, task: &TaskAddress, _stream: Stream, bytes: &[u8]) {
        let mut inner = self.lock();
        let whole = inner
            .unfinished
            .entry(task.clone())
            .or_default()
            .push(bytes);
        let taken: Vec<&[u8]> = Lines::split(&whole).collect();
        inner.write(task, &taken);
    }

    fn settled(&self, report: &TaskReport) {
        let mut inner = self.lock();
        if let Some(mut lines) = inner.unfinished.remove(&report.task) {
            let last = lines.rest();
            if !last.is_empty() {
                inner.write(&report.task, &[&last]);
            }
        }
        if let Some(row) = inner.document.row_mut(&report.task) {
            row.status.state = report.state;
            row.status.reason = report.reason.clone();
            row.running = false;
            row.keep_failure = matches!(report.state, TaskState::Failed | TaskState::Blocked);
        }
    }
}

/// A line as the views show it: lossy UTF-8 without terminal escape
/// sequences, with a tab as four spaces and no other control character, so
/// that a task's colours and cursor moves cannot reach the screen.
fn clean(line: &[u8]) -> String {
    let text = String::from_utf8_lossy(line);
    let mut cleaned = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => skip_escape(&mut characters),
            '\t' => cleaned.push_str("    "),
            control if control.is_control() => {}
            shown => cleaned.push(shown),
        }
    }
    cleaned
}

/// Drops the rest of the escape sequence that just began: a `[` sequence up
/// to its final byte, an `]` sequence up to the bell or `ESC \`, or one
/// character.
fn skip_escape(characters: &mut Chars<'_>) {
    match characters.next() {
        Some('[') => {
            for character in characters.by_ref() {
                if ('@'..='~').contains(&character) {
                    break;
                }
            }
        }
        Some(']') => {
            while let Some(character) = characters.next() {
                if character == '\u{7}'
                    || (character == '\u{1b}' && characters.next() == Some('\\'))
                {
                    break;
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_shows_no_escape_sequence_and_no_control_character() {
        assert_eq!(clean(b"\x1b[31mred\x1b[0m\tok\r\x07"), "red    ok");
        assert_eq!(clean(b"\x1b]0;title\x07after"), "after");
        assert_eq!(clean(b"caf\xc3\xa9"), "caf\u{e9}");
    }
}
