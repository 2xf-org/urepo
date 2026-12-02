//! The machine `urepo` runs on.

use std::env;
use std::future::Future;
use std::io::{self, BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::runtime::{Builder, Runtime};

use crate::clock::{Instant, Timestamp};
use crate::error::{Error, Result};
use crate::file::{Created, Entry, Metadata};
use crate::host::{Architecture, OperatingSystem, Platform};
use crate::http::{Request, Response};
use crate::process::{Child, Command};
use crate::real::{child, files, listener, network};
use crate::serve::{Handler, Serving};
use crate::sys::{BoxFuture, Sys};

/// The real world, as a [`Sys`].
///
/// It owns a Tokio runtime. Its futures must be polled inside
/// [`Real::block_on`], which [`run`](crate::real::run) does for the binary.
pub struct Real {
    runtime: Runtime,
    client: reqwest::Client,
    started: std::time::Instant,
}

impl Real {
    /// Starts the runtime and the HTTP client.
    ///
    /// # Errors
    ///
    /// [`Error::Host`] when the system refuses the runtime's threads or the
    /// client's certificates.
    pub fn new() -> Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|error| Error::Host {
                reason: format!("cannot start the runtime: {error}"),
            })?;
        let client = reqwest::Client::builder()
            .build()
            .map_err(|error| Error::Host {
                reason: format!("cannot start the HTTP client: {error}"),
            })?;
        Ok(Self {
            runtime,
            client,
            started: std::time::Instant::now(),
        })
    }

    /// Runs `future` to the end on this machine's runtime.
    ///
    /// # Panics
    ///
    /// When it is called from inside another `block_on`.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }
}

impl Sys for Real {
    fn now(&self) -> Instant {
        Instant::from_elapsed(self.started.elapsed())
    }

    fn wall(&self) -> Timestamp {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Timestamp::from_unix(since_epoch)
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        let _context = self.runtime.enter();
        Box::pin(tokio::time::sleep(duration))
    }

    fn random(&self) -> u64 {
        getrandom::u64().expect("the system's random source never fails once the system has booted")
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        std::fs::read(path).map_err(|error| files::failure("read", path, &error))
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<Created> {
        files::write_new(path, bytes)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        std::fs::rename(from, to).map_err(|error| files::failure("rename", from, &error))
    }

    fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        files::list(path)
    }

    fn metadata(&self, path: &Path) -> Result<Option<Metadata>> {
        files::metadata(path)
    }

    fn create_folder(&self, path: &Path) -> Result<()> {
        std::fs::create_dir_all(path).map_err(|error| files::failure("create", path, &error))
    }

    fn remove(&self, path: &Path) -> Result<()> {
        files::remove(path)
    }

    fn copy(&self, from: &Path, to: &Path) -> Result<()> {
        files::copy(from, to)
    }

    fn set_executable(&self, path: &Path, executable: bool) -> Result<()> {
        files::set_executable(path, executable)
    }

    fn link(&self, target: &Path, path: &Path) -> Result<()> {
        files::link(target, path)
    }

    fn spawn(&self, command: Command) -> Result<Box<dyn Child>> {
        let _context = self.runtime.enter();
        Ok(Box::new(child::spawn(command)?))
    }

    fn http(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        Box::pin(network::send(&self.client, request))
    }

    fn serve(&self, port: u16, handler: Handler) -> Result<Serving<'_>> {
        let _context = self.runtime.enter();
        let bound = listener::bind(port)?;
        Ok(Serving {
            port: listener::port(&bound)?,
            until_dropped: Box::pin(listener::serve(bound, handler)),
        })
    }

    fn variable(&self, name: &str) -> Option<String> {
        env::var(name).ok()
    }

    fn variables(&self) -> Vec<(String, String)> {
        let mut variables: Vec<(String, String)> = env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        variables.sort();
        variables
    }

    fn platform(&self) -> Platform {
        Platform {
            operating_system: if cfg!(target_os = "macos") {
                OperatingSystem::Macos
            } else if cfg!(windows) {
                OperatingSystem::Windows
            } else {
                OperatingSystem::Linux
            },
            architecture: if cfg!(target_arch = "aarch64") {
                Architecture::Aarch64
            } else {
                Architecture::X86_64
            },
        }
    }

    fn processors(&self) -> usize {
        thread::available_parallelism().map_or(1, usize::from)
    }

    fn current_folder(&self) -> Result<PathBuf> {
        env::current_dir().map_err(|error| Error::Host {
            reason: format!("cannot read the current folder: {error}"),
        })
    }

    fn home_folder(&self) -> Result<PathBuf> {
        env::home_dir().ok_or_else(|| Error::Host {
            reason: "the user has no home folder".to_owned(),
        })
    }

    fn terminal(&self) -> bool {
        io::stdin().is_terminal() && io::stderr().is_terminal()
    }

    fn read_line(&self) -> Result<Option<String>> {
        let mut line = String::new();
        let read = io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|error| Error::Host {
                reason: format!("cannot read the standard input: {error}"),
            })?;
        if read == 0 {
            return Ok(None);
        }
        let end = line.trim_end_matches(['\n', '\r']).len();
        line.truncate(end);
        Ok(Some(line))
    }
}
