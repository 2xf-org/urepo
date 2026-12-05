//! What a simulated process does.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::process::{Chunk, Command, Exit, Stream};
use crate::sim::files::{self, Files};

/// A process that a simulated world was asked to start, as a process
/// handler sees it.
pub struct Invocation<'world> {
    /// The command, as the program passed it to
    /// [`Sys::spawn`](crate::Sys::spawn).
    pub command: &'world Command,
    /// The world's files when the process starts.
    pub files: &'world Files,
}

impl Invocation<'_> {
    /// The script of `sh -c <script>`, which is how the core runs a task, or
    /// `None` for any other command.
    #[must_use]
    pub fn script(&self) -> Option<&str> {
        let shell = Path::new(&self.command.program).file_name()? == "sh";
        match self.command.arguments.as_slice() {
            [flag, script] if shell && flag == "-c" => Some(script),
            _ => None,
        }
    }

    /// The folder the process starts in.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.command.folder
    }

    /// A variable the process sees.
    #[must_use]
    pub fn variable(&self, name: &str) -> Option<&str> {
        self.command.variables.get(name).map(String::as_str)
    }

    /// The contents of a file, with a relative `path` taken from the
    /// process's folder.
    #[must_use]
    pub fn read(&self, path: impl AsRef<Path>) -> Option<&[u8]> {
        self.files
            .read(files::absolute(&self.command.folder, path.as_ref()))
    }
}

/// What a process makes at a path when it exits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    /// A file with these bytes.
    File(Vec<u8>),
    /// A symbolic link to this target.
    Link(PathBuf),
}

/// What a simulated process writes, how long it runs, and how it exits.
///
/// Its output arrives through [`Child::next`](crate::Child::next) in order,
/// spread over its duration; its files and links appear when it exits. A
/// duration left unset is drawn from the seed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Behaviour {
    pub(crate) output: Vec<Chunk>,
    pub(crate) writes: Vec<(PathBuf, Made)>,
    pub(crate) duration: Option<Duration>,
    pub(crate) exit: Exit,
}

impl Behaviour {
    /// A process that writes nothing and exits with `status`.
    #[must_use]
    pub const fn exit(status: i32) -> Self {
        Self {
            output: Vec::new(),
            writes: Vec::new(),
            duration: None,
            exit: Exit {
                status: Some(status),
            },
        }
    }

    /// Adds a chunk of standard output.
    #[must_use]
    pub fn stdout(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.output.push(Chunk {
            stream: Stream::Out,
            bytes: bytes.into(),
        });
        self
    }

    /// Adds a chunk of standard error.
    #[must_use]
    pub fn stderr(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.output.push(Chunk {
            stream: Stream::Error,
            bytes: bytes.into(),
        });
        self
    }

    /// Adds a file that the process writes, in place of a file there, with a
    /// relative `path` taken from the process's folder.
    #[must_use]
    pub fn writes(mut self, path: impl Into<PathBuf>, bytes: impl Into<Vec<u8>>) -> Self {
        self.writes.push((path.into(), Made::File(bytes.into())));
        self
    }

    /// Adds a symbolic link to `target` that the process makes where no
    /// entry is, with a relative `path` taken from the process's folder.
    #[must_use]
    pub fn links(mut self, path: impl Into<PathBuf>, target: impl Into<PathBuf>) -> Self {
        self.writes.push((path.into(), Made::Link(target.into())));
        self
    }

    /// Makes the process run for exactly `duration`.
    #[must_use]
    pub const fn lasting(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        Command::shell(script, PathBuf::from("/work"))
    }

    #[test]
    fn a_shell_command_shows_its_script() {
        let files = Files::default();
        let command = shell("cargo test");
        let invocation = Invocation {
            command: &command,
            files: &files,
        };
        assert_eq!(invocation.script(), Some("cargo test"));
    }

    #[test]
    fn another_program_has_no_script() {
        let files = Files::default();
        let mut command = shell("cargo test");
        command.program = "cargo".to_owned();
        let invocation = Invocation {
            command: &command,
            files: &files,
        };
        assert_eq!(invocation.script(), None);
    }
}
