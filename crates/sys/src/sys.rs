//! The trait every other crate reaches the world through.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use crate::clock::{Instant, Timestamp};
#[cfg(doc)]
use crate::error::Error;
use crate::error::Result;
use crate::file::{Created, Entry, Found, Metadata, Put};
use crate::host::Platform;
use crate::http::{Request, Response};
use crate::process::{Child, Command, Exit};
use crate::signal::Signal;

/// A future that a [`Sys`] returns, boxed so that the trait stays object safe.
pub type BoxFuture<'sys, T> = Pin<Box<dyn Future<Output = T> + Send + 'sys>>;

/// The world, as urepo sees it.
///
/// The core takes a `&dyn Sys` as an argument and never names a clock, a file
/// API, a process API, a socket, or a random source itself, so the simulator
/// can replace all of them and replay a run from its seed. File calls are
/// synchronous. Waiting, processes, and the network are futures, which the
/// core polls together and never spawns, so the implementation decides the
/// order in which concurrent work proceeds.
pub trait Sys: Send + Sync {
    /// The monotonic clock, for durations.
    fn now(&self) -> Instant;

    /// The wall clock, for records.
    fn wall(&self) -> Timestamp;

    /// Waits for `duration`.
    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()>;

    /// A random number.
    fn random(&self) -> u64;

    /// Reads a whole file.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when nothing is at `path`, and [`Error::File`] when the system refuses the call.
    fn read(&self, path: &Path) -> Result<Vec<u8>>;

    /// Creates a file with `bytes` when no entry has its path, and creates its
    /// missing parent folders. The file appears whole or not at all.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<Created>;

    /// Moves a file or a folder to `to` in one step, in place of a file there.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when nothing is at `from`, and [`Error::File`] when the system refuses the call.
    fn rename(&self, from: &Path, to: &Path) -> Result<()>;

    /// The entries of a folder, sorted by name.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when nothing is at `path`, and [`Error::File`] when the system refuses the call.
    fn list(&self, path: &Path) -> Result<Vec<Entry>>;

    /// What is at `path`, or `None` when nothing is. A symbolic link is not
    /// followed.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn metadata(&self, path: &Path) -> Result<Option<Metadata>>;

    /// Creates a folder and its missing parents. An existing folder is left
    /// as it is.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn create_folder(&self, path: &Path) -> Result<()>;

    /// Removes a file, a symbolic link, or a folder with everything in it.
    /// Removing what is not there succeeds.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn remove(&self, path: &Path) -> Result<()>;

    /// Copies one file to `to`, in place of a file there, by cloning where the
    /// file system supports it and by copying otherwise, never by a hard
    /// link. The copy keeps the executable bit.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when nothing is at `from`, and [`Error::File`] when the system refuses the call.
    fn copy(&self, from: &Path, to: &Path) -> Result<()>;

    /// Sets or clears the executable bit of a file. It does nothing on a
    /// platform without one.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when nothing is at `path`, and [`Error::File`] when the system refuses the call.
    fn set_executable(&self, path: &Path, executable: bool) -> Result<()>;

    /// The target of the symbolic link at `path`, as the link writes it. The
    /// target is not followed.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] when nothing is at `path`, and [`Error::File`] when
    /// `path` is not a symbolic link or the system refuses the call.
    fn read_link(&self, path: &Path) -> Result<PathBuf>;

    /// Creates a symbolic link at `path` that points to `target`.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn link(&self, target: &Path, path: &Path) -> Result<()>;

    /// What is at `path`, a relative path below the folder `base`, or `None`
    /// when nothing is there. No symbolic link is followed at any name of
    /// `path`. `base` itself is followed.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a name on the way is a symbolic link, when `path`
    /// is not a relative path of names, or when the system refuses the call.
    fn look_below(&self, base: &Path, path: &Path) -> Result<Option<Found>>;

    /// Reads the regular file at `path`, a relative path below the folder
    /// `base`, in pieces, and gives each piece to `each`. No symbolic link
    /// is followed at any name of `path`, and nothing but a regular file is
    /// opened. It returns the permission bits of the file, or `None` when
    /// nothing is there.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a name on the way is a symbolic link, when
    /// `path` is not a regular file, when `path` is not a relative path of
    /// names, or when the system refuses the call.
    fn read_below(
        &self,
        base: &Path,
        path: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>>;

    /// Copies the regular file at `path`, a relative path below the folder
    /// `base`, to the new file `to`, which only its owner can read, and
    /// gives each piece that it copies to `each`. It follows no link and
    /// opens nothing but a regular file, as [`Sys::read_below`] does, and
    /// creates the missing parent folders of `to`. It returns the
    /// permission bits of the file, or `None` when nothing is there.
    ///
    /// # Errors
    ///
    /// The errors of [`Sys::read_below`], and [`Error::File`] when an entry
    /// is at `to`, or when the system refuses a write.
    fn copy_below(
        &self,
        base: &Path,
        path: &Path,
        to: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>>;

    /// Makes the folder `path`, and its missing parents, so that only its
    /// owner can open it. A folder, or a link to one, that is already at
    /// `path` keeps its permission bits. It does nothing more on a platform
    /// without permission bits.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn create_private_folder(&self, path: &Path) -> Result<()>;

    /// Makes the folder `path`, which only its owner can open, only when no
    /// entry has its name, and makes its missing parents.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn create_new_folder(&self, path: &Path) -> Result<Created>;

    /// Puts `put` at `path`, a relative path below the folder `base`, in
    /// place of a file or a link there, and creates the missing folders on
    /// the way. No symbolic link is followed at any name of `path`, and what
    /// is put appears whole or not at all. A file gets exactly its
    /// permission bits.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a name on the way is a symbolic link or a file,
    /// when a folder is at `path`, when `path` is not a relative path of
    /// names, or when the system refuses the call.
    fn put_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()>;

    /// Puts `put` at `path`, a relative path below the folder `base`, only
    /// when nothing is there, as [`Sys::put_below`] does otherwise. What is
    /// at `path` when the call ends is never replaced.
    ///
    /// # Errors
    ///
    /// The errors of [`Sys::put_below`], and [`Error::File`] when an entry
    /// is at `path`.
    fn create_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()>;

    /// Gives the folder at `path`, a relative path below the folder `base`,
    /// exactly the permission bits `mode`. No symbolic link is followed at
    /// any name of `path`. It does nothing more on a platform without
    /// permission bits.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a name on the way is a symbolic link, when no
    /// folder is at `path`, or when the system refuses the call.
    fn set_folder_mode_below(&self, base: &Path, path: &Path, mode: u32) -> Result<()>;

    /// Removes the file, the link, or the empty folder at `path`, a relative
    /// path below the folder `base`, and never a folder that holds
    /// something. No symbolic link is followed at any name of `path`.
    /// Removing what is not there succeeds.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when a name on the way is a symbolic link, when a
    /// folder that is not empty is at `path`, when `path` is not a relative
    /// path of names, or when the system refuses the call.
    fn remove_below(&self, base: &Path, path: &Path) -> Result<()>;

    /// Starts a process.
    ///
    /// # Errors
    ///
    /// [`Error::Process`] when the program cannot start.
    fn spawn(&self, command: Command) -> Result<Box<dyn Child>>;

    /// Runs `command` in place of `urepo`, with the input and the output of
    /// `urepo`, and returns how it ended. On Unix the program replaces the
    /// process, so this returns only when the program cannot start. On
    /// Windows the program is a child, and `urepo` ignores Ctrl-C while it
    /// waits for it.
    ///
    /// # Errors
    ///
    /// [`Error::Process`] when the program cannot start.
    fn run_in_place(&self, command: Command) -> BoxFuture<'_, Result<Exit>> {
        Box::pin(async move { self.spawn(command)?.wait().await })
    }

    /// Makes `path` a second name of the file `target`, or a copy of it where
    /// the world has no such names.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when the system refuses the call.
    fn hard_link(&self, target: &Path, path: &Path) -> Result<()> {
        self.copy(target, path)
    }

    /// Sends one HTTP request and reads the whole response.
    ///
    /// # Errors
    ///
    /// [`Error::Network`] when no response arrives. A response of any status is `Ok`.
    fn http(&self, request: Request) -> BoxFuture<'_, Result<Response>>;

    /// The name that the command was started by, without its folder and its
    /// extension, such as `urepo`, or `node` for an entry of `~/.urepo/bin`.
    fn program(&self) -> String;

    /// The arguments the command was started with, without the program's
    /// own name. An argument that is not Unicode is converted lossily.
    fn arguments(&self) -> Vec<String>;

    /// A variable of the caller.
    fn variable(&self, name: &str) -> Option<String>;

    /// Every variable of the caller, sorted by name. A variable
    /// whose name or value is not Unicode is left out.
    fn variables(&self) -> Vec<(String, String)>;

    /// Whether a program on this machine holds the TCP port `port`, so that
    /// another cannot listen on it.
    fn port_in_use(&self, port: u16) -> bool;

    /// The operating system and processor of this machine.
    fn platform(&self) -> Platform;

    /// How many processors this machine has.
    fn processors(&self) -> usize;

    /// The folder the command was started in.
    ///
    /// # Errors
    ///
    /// [`Error::Host`] when the folder is gone or cannot be named.
    fn current_folder(&self) -> Result<PathBuf>;

    /// The home folder of the user, which holds `.urepo`.
    ///
    /// # Errors
    ///
    /// [`Error::Host`] when the machine names no home folder.
    fn home_folder(&self) -> Result<PathBuf>;

    /// `path` as the disk names it: absolute, with no link and no `.` or
    /// `..` on its way. It is `path` itself on a platform where urepo does
    /// not resolve links.
    ///
    /// # Errors
    ///
    /// [`Error::File`] when nothing is at `path`, or the system refuses the
    /// call.
    fn real_path(&self, path: &Path) -> Result<PathBuf>;

    /// Whether a person is at a terminal, so that a confirmation can be asked.
    fn terminal(&self) -> bool;

    /// Reads one line that a person types, without its line ending, or `None`
    /// at the end of the input.
    ///
    /// # Errors
    ///
    /// [`Error::Host`] when the input cannot be read.
    fn read_line(&self) -> Result<Option<String>>;

    /// Waits until something outside asks `urepo` to stop, and says how. It
    /// is ready at once when that already happened. A caller that waits for
    /// it stops its own work, such as the processes it started, and ends
    /// with the signal's [`exit_status`](Signal::exit_status).
    fn signal(&self) -> BoxFuture<'_, Signal>;
}
