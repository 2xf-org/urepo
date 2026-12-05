//! Real processes.

use std::path::PathBuf;
use std::process::Stdio;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::error::{Error, Result};
use crate::process::{Child, Chunk, Command, Exit, Input, Output, Stream};
use crate::sys::BoxFuture;

/// A process that [`spawn`] started.
pub(crate) struct RealChild {
    child: tokio::process::Child,
    program: String,
    /// The process identifier, which is also its group's on Unix.
    id: Option<u32>,
    output: UnboundedReceiver<Chunk>,
}

/// Starts `command` with exactly its variables, in its folder, and on Unix
/// in a new process group. It must run inside a Tokio runtime.
pub(crate) fn spawn(command: Command) -> Result<RealChild> {
    let failure = |reason: String| Error::Process {
        program: command.program.clone(),
        reason,
    };
    let program = locate(&command).ok_or_else(|| failure("not found on the PATH".to_owned()))?;
    let mut process = tokio::process::Command::new(program);
    process
        .args(&command.arguments)
        .current_dir(&command.folder)
        .env_clear()
        .envs(&command.variables);
    #[cfg(unix)]
    process.process_group(0);
    process.stdin(match command.input {
        Input::Closed => Stdio::null(),
        Input::Bytes(_) => Stdio::piped(),
        Input::Inherited => Stdio::inherit(),
    });
    let (stdout, stderr) = match command.output {
        Output::Captured => (Stdio::piped(), Stdio::piped()),
        Output::Inherited => (Stdio::inherit(), Stdio::inherit()),
    };
    process.stdout(stdout).stderr(stderr);
    let mut child = process
        .spawn()
        .map_err(|error| failure(error.to_string()))?;

    if let (Input::Bytes(bytes), Some(mut stdin)) = (command.input, child.stdin.take()) {
        tokio::spawn(async move {
            // A process may end without reading its input.
            let _ = stdin.write_all(&bytes).await;
        });
    }
    let (sender, output) = mpsc::unbounded_channel();
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(forward(stdout, Stream::Out, sender.clone()));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(forward(stderr, Stream::Error, sender));
    }
    Ok(RealChild {
        id: child.id(),
        child,
        program: command.program,
        output,
    })
}

/// Runs `command` in place of this process, with its input and output.
/// The program replaces the process, so this returns only its failure.
#[cfg(unix)]
pub(crate) fn run_in_place(command: &Command) -> Result<Exit> {
    use std::os::unix::process::CommandExt as _;
    let error = std::process::Command::new(&command.program)
        .args(&command.arguments)
        .current_dir(&command.folder)
        .env_clear()
        .envs(&command.variables)
        .exec();
    Err(Error::Process {
        program: command.program.clone(),
        reason: error.to_string(),
    })
}

/// Runs `command` as a child with the input and output of this process,
/// and waits for it. The signals that [`run`](crate::real::run) follows
/// already make this process ignore the first Ctrl-C, so the child takes it.
#[cfg(windows)]
pub(crate) fn run_in_place(command: &Command) -> Result<Exit> {
    let status = std::process::Command::new(&command.program)
        .args(&command.arguments)
        .current_dir(&command.folder)
        .env_clear()
        .envs(&command.variables)
        .status()
        .map_err(|error| Error::Process {
            program: command.program.clone(),
            reason: error.to_string(),
        })?;
    Ok(Exit {
        status: status.code(),
    })
}

/// The program to run: `command.program` itself when it is a path, or the
/// first executable of that name on the `PATH` of the command's variables,
/// never on the caller's.
#[cfg(unix)]
fn locate(command: &Command) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    let program = Path::new(&command.program);
    if program.components().count() > 1 {
        return Some(command.folder.join(program));
    }
    let path = command.variables.get("PATH")?;
    std::env::split_paths(path)
        .map(|folder| command.folder.join(folder).join(program))
        .find(|candidate| {
            std::fs::metadata(candidate).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        })
}

/// Windows looks the program up on the `PATH` of the child's variables
/// itself, with the extensions of `PATHEXT`.
#[cfg(not(unix))]
fn locate(command: &Command) -> Option<PathBuf> {
    Some(PathBuf::from(&command.program))
}

/// Sends what `reader` produces to `sender` as chunks of `stream`, until the
/// stream ends or nobody listens.
async fn forward(
    mut reader: impl AsyncRead + Unpin,
    stream: Stream,
    sender: UnboundedSender<Chunk>,
) {
    let mut buffer = vec![0; 8192];
    while let Ok(read @ 1..) = reader.read(&mut buffer).await {
        let chunk = Chunk {
            stream,
            bytes: buffer[..read].to_vec(),
        };
        if sender.send(chunk).is_err() {
            return;
        }
    }
}

impl Child for RealChild {
    fn next(&mut self) -> BoxFuture<'_, Option<Chunk>> {
        Box::pin(self.output.recv())
    }

    fn wait(&mut self) -> BoxFuture<'_, Result<Exit>> {
        Box::pin(async move {
            let status = self.child.wait().await.map_err(|error| Error::Process {
                program: self.program.clone(),
                reason: error.to_string(),
            })?;
            Ok(Exit {
                status: status.code(),
            })
        })
    }

    /// Kills the process group on Unix. On Windows only the process itself
    /// ends: a job object, which would hold its children, needs `unsafe`.
    fn stop(&mut self) -> Result<()> {
        let stopped = stop(&mut self.child, self.id);
        stopped.map_err(|reason| Error::Process {
            program: self.program.clone(),
            reason,
        })
    }
}

#[cfg(unix)]
fn stop(_child: &mut tokio::process::Child, id: Option<u32>) -> std::result::Result<(), String> {
    use rustix::io::Errno;
    use rustix::process::{Pid, Signal};
    let Some(group) = id
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw)
    else {
        return Ok(());
    };
    match rustix::process::kill_process_group(group, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(not(unix))]
fn stop(child: &mut tokio::process::Child, _id: Option<u32>) -> std::result::Result<(), String> {
    match child.start_kill() {
        Err(error) if error.kind() != std::io::ErrorKind::InvalidInput => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// A child dropped while it runs is stopped, so that cancelling the future
/// that holds it does not leave its processes behind.
impl Drop for RealChild {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = stop(&mut self.child, self.id);
        }
    }
}
