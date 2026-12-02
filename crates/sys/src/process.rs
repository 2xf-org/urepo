//! Starting a process and following it.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::PathBuf;

use crate::error::Result;
use crate::sys::BoxFuture;

/// What a process reads on its standard input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Input {
    /// Nothing: the input is closed.
    #[default]
    Closed,
    /// These bytes, then the end of the input.
    Bytes(Vec<u8>),
    /// The input of `urepo` itself.
    Inherited,
}

/// Where the output of a process goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Output {
    /// To [`Child::next`], in the order the process wrote it.
    #[default]
    Captured,
    /// To the output of `urepo` itself.
    Inherited,
}

/// A process to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// The program, as a path or as a name to find on the `PATH` in `variables`.
    pub program: String,
    /// The arguments after the program.
    pub arguments: Vec<String>,
    /// The folder the process starts in.
    pub folder: PathBuf,
    /// Every variable the process sees. None of the caller's variables is
    /// added: [`Variables`](crate::Variables) builds them from it.
    pub variables: BTreeMap<String, String>,
    /// What the process reads.
    pub input: Input,
    /// Where its output goes.
    pub output: Output,
}

impl Command {
    /// `sh -c <script>` in `folder`, with no variables, a closed input and
    /// captured output. This is the one place a shell is started.
    #[must_use]
    pub fn shell(script: &str, folder: PathBuf) -> Self {
        Self {
            program: "sh".to_owned(),
            arguments: vec!["-c".to_owned(), script.to_owned()],
            folder,
            variables: BTreeMap::new(),
            input: Input::Closed,
            output: Output::Captured,
        }
    }

    /// `text` as one word for the shell of [`Command::shell`]: in single
    /// quotes, each quote inside written as `'\''`.
    #[must_use]
    pub fn quote(text: &str) -> String {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// Which stream a chunk of output was written to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stream {
    /// Standard output.
    Out,
    /// Standard error.
    Error,
}

/// Some output of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// The stream it was written to.
    pub stream: Stream,
    /// The bytes, which may end in the middle of a line.
    pub bytes: Vec<u8>,
}

/// How a process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    /// The exit status, or `None` when a signal ended the process.
    pub status: Option<i32>,
}

impl Exit {
    /// Whether the process exited with status zero.
    #[must_use]
    pub const fn success(self) -> bool {
        matches!(self.status, Some(0))
    }
}

/// How the process ended, as a phrase that follows its name: `exited with
/// status 3`, or `was ended by a signal`.
impl Display for Exit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(status) => write!(formatter, "exited with status {status}"),
            None => formatter.write_str("was ended by a signal"),
        }
    }
}

/// What a process wrote and how it ended, from `Child::finish`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    /// How it ended.
    pub exit: Exit,
    /// Its captured output, in the order it arrived.
    pub output: Vec<Chunk>,
}

impl Finished {
    /// Everything written to standard output.
    #[must_use]
    pub fn stdout(&self) -> Vec<u8> {
        self.bytes(Some(Stream::Out))
    }

    /// Everything written to standard error.
    #[must_use]
    pub fn stderr(&self) -> Vec<u8> {
        self.bytes(Some(Stream::Error))
    }

    /// Both streams, interleaved in the order they arrived.
    #[must_use]
    pub fn interleaved(&self) -> Vec<u8> {
        self.bytes(None)
    }

    fn bytes(&self, stream: Option<Stream>) -> Vec<u8> {
        self.output
            .iter()
            .filter(|chunk| stream.is_none_or(|stream| chunk.stream == stream))
            .flat_map(|chunk| chunk.bytes.iter().copied())
            .collect()
    }
}

/// A process that [`Sys::spawn`](crate::Sys::spawn) started.
pub trait Child: Send {
    /// The next captured output, or `None` once both streams have ended.
    fn next(&mut self) -> BoxFuture<'_, Option<Chunk>>;

    /// Waits for the process to end.
    fn wait(&mut self) -> BoxFuture<'_, Result<Exit>>;

    /// Ends the process and every process it started.
    ///
    /// # Errors
    ///
    /// [`Error::Process`](crate::Error::Process) when the system refuses to end it.
    fn stop(&mut self) -> Result<()>;
}

impl dyn Child {
    /// Follows the process to its end, handing `each` every chunk of output
    /// as it arrives, and returns how it ended. Every caller outside this
    /// crate follows a process through this method or `Child::finish`.
    ///
    /// # Errors
    ///
    /// [`Error::Process`](crate::Error::Process) when the process is lost.
    pub async fn follow(&mut self, mut each: impl FnMut(Chunk) + Send) -> Result<Exit> {
        while let Some(chunk) = self.next().await {
            each(chunk);
        }
        self.wait().await
    }

    /// Waits for the process to end, and keeps what it wrote.
    ///
    /// # Errors
    ///
    /// [`Error::Process`](crate::Error::Process) when the process is lost.
    pub async fn finish(&mut self) -> Result<Finished> {
        let mut output = Vec::new();
        let exit = self.follow(|chunk| output.push(chunk)).await?;
        Ok(Finished { exit, output })
    }
}
