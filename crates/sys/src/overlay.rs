//! A world that answers a few questions differently from the one beneath it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::clock::{Instant, Timestamp};
use crate::error::Result;
use crate::file::{Created, Entry, Found, Metadata, Put};
use crate::host::Platform;
use crate::http::{Request, Response};
use crate::process::{Child, Command, Exit};
use crate::signal::Signal;
use crate::sys::{BoxFuture, Sys};

/// `sys` with some of the caller's variables replaced or hidden. Every other
/// call goes to `sys`. It is the
/// one [`Sys`] beside the real and the simulated world, so that a new method
/// of the trait is forwarded in one place.
pub struct Overlay<'sys> {
    sys: &'sys dyn Sys,
    /// Each variable answered differently, `None` for one hidden.
    variables: BTreeMap<String, Option<String>>,
}

impl<'sys> Overlay<'sys> {
    /// `sys`, unchanged until a `with_` method replaces an answer.
    #[must_use]
    pub const fn new(sys: &'sys dyn Sys) -> Self {
        Self {
            sys,
            variables: BTreeMap::new(),
        }
    }

    /// Answers `value` for the caller's variable `name`, set or not beneath.
    #[must_use]
    pub fn with_variable(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.variables.insert(name.into(), Some(value.into()));
        self
    }

    /// Answers that the caller's variable `name` is not set, set or not
    /// beneath.
    #[must_use]
    pub fn without_variable(mut self, name: impl Into<String>) -> Self {
        self.variables.insert(name.into(), None);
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

    fn read_link(&self, path: &Path) -> Result<PathBuf> {
        self.sys.read_link(path)
    }

    fn link(&self, target: &Path, path: &Path) -> Result<()> {
        self.sys.link(target, path)
    }

    fn look_below(&self, base: &Path, path: &Path) -> Result<Option<Found>> {
        self.sys.look_below(base, path)
    }

    fn read_below(
        &self,
        base: &Path,
        path: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        self.sys.read_below(base, path, each)
    }

    fn copy_below(
        &self,
        base: &Path,
        path: &Path,
        to: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        self.sys.copy_below(base, path, to, each)
    }

    fn create_private_folder(&self, path: &Path) -> Result<()> {
        self.sys.create_private_folder(path)
    }

    fn real_path(&self, path: &Path) -> Result<PathBuf> {
        self.sys.real_path(path)
    }

    fn create_new_folder(&self, path: &Path) -> Result<Created> {
        self.sys.create_new_folder(path)
    }

    fn set_folder_mode_below(&self, base: &Path, path: &Path, mode: u32) -> Result<()> {
        self.sys.set_folder_mode_below(base, path, mode)
    }

    fn put_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        self.sys.put_below(base, path, put)
    }

    fn create_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        self.sys.create_below(base, path, put)
    }

    fn remove_below(&self, base: &Path, path: &Path) -> Result<()> {
        self.sys.remove_below(base, path)
    }

    fn spawn(&self, command: Command) -> Result<Box<dyn Child>> {
        self.sys.spawn(command)
    }

    fn run_in_place(&self, command: Command) -> BoxFuture<'_, Result<Exit>> {
        self.sys.run_in_place(command)
    }

    fn hard_link(&self, target: &Path, path: &Path) -> Result<()> {
        self.sys.hard_link(target, path)
    }

    fn http(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        self.sys.http(request)
    }

    fn variable(&self, name: &str) -> Option<String> {
        match self.variables.get(name) {
            Some(value) => value.clone(),
            None => self.sys.variable(name),
        }
    }

    fn program(&self) -> String {
        self.sys.program()
    }

    fn arguments(&self) -> Vec<String> {
        self.sys.arguments()
    }

    fn variables(&self) -> Vec<(String, String)> {
        let mut variables = self.sys.variables();
        if !self.variables.is_empty() {
            variables.retain(|(name, _)| !self.variables.contains_key(name));
            variables.extend(
                self.variables
                    .iter()
                    .filter_map(|(name, value)| Some((name.clone(), value.clone()?))),
            );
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
        self.sys.terminal()
    }

    fn read_line(&self) -> Result<Option<String>> {
        self.sys.read_line()
    }

    fn signal(&self) -> BoxFuture<'_, Signal> {
        self.sys.signal()
    }
}
