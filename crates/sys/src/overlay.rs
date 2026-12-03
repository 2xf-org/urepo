//! A world that answers a few questions differently from the one beneath it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::clock::{Instant, Timestamp};
use crate::error::Result;
use crate::file::{Created, Entry, Metadata};
use crate::host::Platform;
use crate::http::{Request, Response};
use crate::process::{Child, Command};
use crate::sys::{BoxFuture, Sys};

/// `sys` with some of its answers replaced: some of the caller's variables,
/// or the person at its terminal. Every other call goes to `sys`. It is the
/// one [`Sys`] beside the real and the simulated world, so that a new method
/// of the trait is forwarded in one place.
pub struct Overlay<'sys> {
    sys: &'sys dyn Sys,
    variables: BTreeMap<String, String>,
    unattended: bool,
}

impl<'sys> Overlay<'sys> {
    /// `sys`, unchanged until a `with_` method replaces an answer.
    #[must_use]
    pub const fn new(sys: &'sys dyn Sys) -> Self {
        Self {
            sys,
            variables: BTreeMap::new(),
            unattended: false,
        }
    }

    /// Answers `value` for the caller's variable `name`, set or not beneath.
    #[must_use]
    pub fn with_variable(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.variables.insert(name.into(), value.into());
        self
    }

    /// Says that no person is at a terminal, and reads no line.
    #[must_use]
    pub const fn unattended(mut self) -> Self {
        self.unattended = true;
        self
    }
}

impl Sys for Overlay<'_> {
    fn now(&self) -> Instant {
        self.sys.now()
    }

    fn wall(&self) -> Timestamp {
        self.sys.wall()
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        self.sys.sleep(duration)
    }

    fn random(&self) -> u64 {
        self.sys.random()
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.sys.read(path)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<Created> {
        self.sys.write_new(path, bytes)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        self.sys.rename(from, to)
    }

    fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        self.sys.list(path)
    }

    fn metadata(&self, path: &Path) -> Result<Option<Metadata>> {
        self.sys.metadata(path)
    }

    fn create_folder(&self, path: &Path) -> Result<()> {
        self.sys.create_folder(path)
    }

    fn remove(&self, path: &Path) -> Result<()> {
        self.sys.remove(path)
    }

    fn copy(&self, from: &Path, to: &Path) -> Result<()> {
        self.sys.copy(from, to)
    }

    fn set_executable(&self, path: &Path, executable: bool) -> Result<()> {
        self.sys.set_executable(path, executable)
    }

    fn link(&self, target: &Path, path: &Path) -> Result<()> {
        self.sys.link(target, path)
    }

    fn spawn(&self, command: Command) -> Result<Box<dyn Child>> {
        self.sys.spawn(command)
    }

    fn http(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        self.sys.http(request)
    }

    fn variable(&self, name: &str) -> Option<String> {
        match self.variables.get(name) {
            Some(value) => Some(value.clone()),
            None => self.sys.variable(name),
        }
    }

    fn arguments(&self) -> Vec<String> {
        self.sys.arguments()
    }

    fn variables(&self) -> Vec<(String, String)> {
        let mut variables = self.sys.variables();
        if !self.variables.is_empty() {
            variables.retain(|(name, _)| !self.variables.contains_key(name));
            variables.extend(self.variables.clone());
            variables.sort();
        }
        variables
    }

    fn port_in_use(&self, port: u16) -> bool {
        self.sys.port_in_use(port)
    }

    fn platform(&self) -> Platform {
        self.sys.platform()
    }

    fn processors(&self) -> usize {
        self.sys.processors()
    }

    fn current_folder(&self) -> Result<PathBuf> {
        self.sys.current_folder()
    }

    fn home_folder(&self) -> Result<PathBuf> {
        self.sys.home_folder()
    }

    fn terminal(&self) -> bool {
        !self.unattended && self.sys.terminal()
    }

    fn read_line(&self) -> Result<Option<String>> {
        if self.unattended {
            return Ok(None);
        }
        self.sys.read_line()
    }
}
