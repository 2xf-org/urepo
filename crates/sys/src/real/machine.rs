//! The machine `urepo` runs on.

use std::env;
use std::future::Future;
use std::io::{self, BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::runtime::{Builder, Runtime};
use tokio::sync::watch;

use crate::clock::{Instant, Timestamp};
use crate::error::{Error, Result};
use crate::file::{Created, Entry, Found, Metadata, Put};
use crate::host::{Architecture, OperatingSystem, Platform};
use crate::http::{Request, Response};
use crate::process::{Child, Command, Exit};
use crate::real::signals::{self, Received};
use crate::real::{below, child, files, network};
use crate::signal::Signal;
use crate::sys::{BoxFuture, Sys};

/// The real world, as a [`Sys`].
///
/// It owns a Tokio runtime. Its futures must be polled inside
/// [`Real::block_on`], which [`run`](crate::real::run) does for the binary.
pub struct Real {
    runtime: Runtime,
    client: reqwest::Client,
    started: std::time::Instant,
    received: Received,
}

impl Real {
    /// Starts the runtime and the HTTP client.
    ///
    /// # Errors
    ///
    /// [`Error::Host`] when the system refuses the runtime or the
    /// client's certificates.
    pub fn new() -> Result<Self> {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| Error::Host {
                reason: format!("cannot start the runtime: {error}"),
            })?;
        // A connection that never opens, or a reply that stops arriving,
        // fails its request instead of hanging the command until a CI job's
        // timeout ends it.
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|error| Error::Host {
                reason: format!("cannot start the HTTP client: {error}"),
            })?;
        let (received, _) = watch::channel(None);
        Ok(Self {
            runtime,
            client,
            started: std::time::Instant::now(),
            received: Arc::new(received),
        })
    }

    /// Takes over the signals that ask the process to stop, `SIGINT` and
    /// `SIGTERM` or Ctrl-C and Ctrl-Break, so that [`Sys::signal`] reports
    /// the first and a second ends the process at once with its exit status.
    /// Until this is called, and when the system refuses, a signal ends the
    /// process as it always does and [`Sys::signal`] never completes.
    pub fn follow_signals(&self) {
        let _context = self.runtime.enter();
        if let Ok(following) = signals::follow(Arc::clone(&self.received)) {
            self.runtime.spawn(following);
        }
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

    fn read_link(&self, path: &Path) -> Result<PathBuf> {
        files::read_link(path)
    }

    fn link(&self, target: &Path, path: &Path) -> Result<()> {
        files::link(target, path)
    }

    fn look_below(&self, base: &Path, path: &Path) -> Result<Option<Found>> {
        below::look(base, path)
    }

    fn read_below(
        &self,
        base: &Path,
        path: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        below::read(base, path, each)
    }

    fn copy_below(
        &self,
        base: &Path,
        path: &Path,
        to: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        below::copy(base, path, to, each)
    }

    fn create_private_folder(&self, path: &Path) -> Result<()> {
        below::create_private_folder(path)
    }

    fn create_new_folder(&self, path: &Path) -> Result<Created> {
        below::create_new_folder(path)
    }

    fn set_folder_mode_below(&self, base: &Path, path: &Path, mode: u32) -> Result<()> {
        below::set_folder_mode(base, path, mode)
    }

    fn put_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        below::put(base, path, put, /* replace */ true)
    }

    fn create_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        below::put(base, path, put, /* replace */ false)
    }

    fn remove_below(&self, base: &Path, path: &Path) -> Result<()> {
        below::remove(base, path)
    }

    fn spawn(&self, command: Command) -> Result<Box<dyn Child>> {
        let _context = self.runtime.enter();
        Ok(Box::new(child::spawn(command)?))
    }

    fn run_in_place(&self, command: Command) -> BoxFuture<'_, Result<Exit>> {
        Box::pin(async move { child::run_in_place(&command) })
    }

    fn hard_link(&self, target: &Path, path: &Path) -> Result<()> {
        std::fs::hard_link(target, path).map_err(|error| files::failure("link", path, &error))
    }

    fn http(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        Box::pin(network::send(&self.client, request))
    }

    fn port_in_use(&self, port: u16) -> bool {
        std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port)).is_err()
    }

    fn program(&self) -> String {
        env::args_os()
            .next()
            .and_then(|program| {
                Path::new(&program)
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_default()
    }

    fn arguments(&self) -> Vec<String> {
        env::args_os()
            .skip(1)
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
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
            reason: format!("cannot read the folder of the command: {error}"),
        })
    }

    fn home_folder(&self) -> Result<PathBuf> {
        home(env::var_os(HOME))
    }

    fn real_path(&self, path: &Path) -> Result<PathBuf> {
        if cfg!(windows) {
            return Ok(path.to_path_buf());
        }
        std::fs::canonicalize(path).map_err(|error| files::failure("read", path, &error))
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

    fn signal(&self) -> BoxFuture<'_, Signal> {
        let mut receiver = self.received.subscribe();
        Box::pin(async move {
            loop {
                if let Some(signal) = *receiver.borrow_and_update() {
                    return signal;
                }
                if receiver.changed().await.is_err() {
                    return std::future::pending().await;
                }
            }
        })
    }
}

/// The variable that names the home folder.
const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// The home folder that the variable [`HOME`] names, when it is absolute.
/// urepo never guesses another folder.
fn home(value: Option<std::ffi::OsString>) -> Result<PathBuf> {
    value
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .ok_or_else(|| Error::Host {
            reason: format!(
                "{HOME} names no absolute folder, so urepo has no folder for its cache\n  fix: set {HOME} to the absolute path of your home folder"
            ),
        })
}

#[cfg(test)]
mod home_tests {
    use super::*;

    #[test]
    fn only_an_absolute_home_folder_is_a_home_folder() {
        let absolute = if cfg!(windows) {
            "C:\\Users\\a"
        } else {
            "/home/a"
        };
        assert_eq!(home(Some(absolute.into())), Ok(PathBuf::from(absolute)));
        for value in [None, Some(""), Some("relative")] {
            let error = home(value.map(Into::into)).unwrap_err().to_string();
            assert!(error.contains("fix: set"), "{error}");
        }
    }
}
