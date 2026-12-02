//! Cutting the output of a process into whole lines as it arrives.

use std::mem;

/// The output of one stream, held until each line is whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    unfinished: Vec<u8>,
}

impl Lines {
    /// Adds `bytes`, and returns the whole lines they complete as they were
    /// written, line endings included, or nothing while the line goes on.
    #[must_use]
    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.unfinished.extend_from_slice(bytes);
        match self.unfinished.iter().rposition(|byte| *byte == b'\n') {
            Some(end) => self.unfinished.drain(..=end).collect(),
            None => Vec::new(),
        }
    }

    /// The line the output ended without a line ending, which empties it.
    #[must_use]
    pub fn rest(&mut self) -> Vec<u8> {
        mem::take(&mut self.unfinished)
    }

    /// Each line of `whole`, which [`push`](Self::push) returned, without its
    /// `\n` or `\r\n`.
    pub fn split(whole: &[u8]) -> impl Iterator<Item = &[u8]> {
        whole.split_inclusive(|byte| *byte == b'\n').map(|line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            line.strip_suffix(b"\r").unwrap_or(line)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_waits_for_its_end() {
        let mut lines = Lines::default();
        assert!(lines.push(b"ready to ac").is_empty());
        assert_eq!(lines.push(b"cept\r\nnext"), b"ready to accept\r\n");
        assert_eq!(lines.rest(), b"next");
        assert!(lines.rest().is_empty());
    }

    #[test]
    fn whole_lines_split_without_their_endings() {
        let split: Vec<&[u8]> = Lines::split(b"one\r\ntwo\n\nthree\n").collect();
        assert_eq!(split, [&b"one"[..], b"two", b"", b"three"]);
    }
}
