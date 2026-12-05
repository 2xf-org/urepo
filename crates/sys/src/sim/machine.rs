//! The simulated machine that one run of a program sees.

use std::fmt::Arguments;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use crate::clock::{Instant, Timestamp};
use crate::error::{Error, Result};
use crate::file::{Created, Entry, Found, Metadata, Put};
use crate::host::{Architecture, OperatingSystem, Platform};
use crate::http::{Request, Response};
use crate::process::{Child, Command};
use crate::signal::Signal;
use crate::sim::files;
use crate::sim::state::{Fired, Shared, State};
use crate::sim::timers::Ticket;
use crate::sim::trace::{self, Describe};
use crate::sys::{BoxFuture, Sys};

/// A [`Sys`] over a world's state. Every call is one step of the trace, and
/// a kill point.
pub(crate) struct Sim {
    shared: Arc<Shared>,
}

/// What `variable` returns, whose value a trace keeps out of its text when
/// the name says it is a secret.
struct Variable {
    secret: bool,
    value: Option<String>,
}

impl Describe for Variable {
    fn describe(&self) -> String {
        if self.secret && self.value.is_some() {
            "\"<secret>\"".to_owned()
        } else {
            self.value.describe()
        }
    }
}

/// What `variables` returns, which a trace writes with the value of every
/// secret replaced, as [`Variable`] does.
struct Variables(Vec<(String, String)>);

impl Describe for Variables {
    fn describe(&self) -> String {
        let pairs: Vec<String> = self
            .0
            .iter()
            .map(|(name, value)| {
                if trace::is_secret(name) {
                    format!("{name}=\"<secret>\"")
                } else {
                    format!("{name}={value:?}")
                }
            })
            .collect();
        format!("[{}]", pairs.join(", "))
    }
}

/// The error of every call after the process was killed. The program never
/// sees it act: its future is dropped as soon as it yields.
fn refusal() -> Error {
    Error::Host {
        reason: "the process was killed".to_owned(),
    }
}

impl Sim {
    pub(crate) const fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }

    /// Takes one step: refuses it when the process is killed, and otherwise
    /// runs `operation` and records `call` with its result.
    fn step<T: Describe>(
        &self,
        call: Arguments<'_>,
        operation: impl FnOnce(&mut State) -> T,
    ) -> Option<T> {
        let mut state = self.shared.state();
        if !state.proceed(&self.shared.trace) {
            return None;
        }
        let result = operation(&mut state);
        state.record(
            &self.shared.trace,
            format!("{call} -> {}", result.describe()),
        );
        Some(result)
    }

    /// Takes a step that changes a file and that a write fault can fail.
    fn write<T: Describe>(
        &self,
        call: Arguments<'_>,
        action: &'static str,
        path: &Path,
        operation: impl FnOnce(&mut State, PathBuf) -> Result<T>,
    ) -> Result<T> {
        self.step(call, |state| {
            let path = files::absolute(&state.host.working_folder, path);
            state.write_fault(action, &path)?;
            operation(state, path)
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    /// Completes the next wait, and wakes what it completed.
    pub(crate) fn fire(&self) -> Fired {
        let fired = self.shared.state().fire(&self.shared.trace);
        if let Fired::Woke(wakers) = &fired {
            for waker in wakers {
                waker.wake_by_ref();
            }
        }
        fired
    }

    pub(crate) fn killed(&self) -> bool {
        self.shared.state().killed
    }
}

impl Sys for Sim {
    fn now(&self) -> Instant {
        self.step(format_args!("now"), |state| state.instant())
            .unwrap_or_default()
    }

    fn wall(&self) -> Timestamp {
        self.step(format_args!("wall"), |state| state.wall())
            .unwrap_or_default()
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        let ticket = self.step(format_args!("sleep {duration:?}"), |state| {
            state.start_sleep(duration)
        });
        Box::pin(Pending {
            sim: self,
            ticket,
            poll: State::poll_sleep,
        })
    }

    fn random(&self) -> u64 {
        self.step(format_args!("random"), |state| state.random.draw())
            .unwrap_or_default()
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.step(format_args!("read {}", path.display()), |state| {
            state
                .files
                .read_file(&files::absolute(&state.host.working_folder, path))
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<Created> {
        self.write(
            format_args!("write_new {} {}", path.display(), trace::bytes(bytes)),
            "write",
            path,
            |state, path| state.files.write_new(&path, bytes),
        )
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        self.write(
            format_args!("rename {} {}", from.display(), to.display()),
            "rename",
            from,
            |state, from| {
                let to = files::absolute(&state.host.working_folder, to);
                state.files.rename(&from, &to)
            },
        )
    }

    fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        self.step(format_args!("list {}", path.display()), |state| {
            state
                .files
                .list(&files::absolute(&state.host.working_folder, path))
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn metadata(&self, path: &Path) -> Result<Option<Metadata>> {
        self.step(format_args!("metadata {}", path.display()), |state| {
            let mut found = state
                .files
                .metadata(files::absolute(&state.host.working_folder, path));
            if state.host.platform.operating_system == OperatingSystem::Windows
                && let Some(metadata) = &mut found
            {
                metadata.executable = false;
            }
            Ok(found)
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn create_folder(&self, path: &Path) -> Result<()> {
        self.write(
            format_args!("create_folder {}", path.display()),
            "create",
            path,
            |state, path| state.files.make_folder(&path),
        )
    }

    fn remove(&self, path: &Path) -> Result<()> {
        self.write(
            format_args!("remove {}", path.display()),
            "remove",
            path,
            |state, path| {
                state.files.remove(&path);
                Ok(())
            },
        )
    }

    fn copy(&self, from: &Path, to: &Path) -> Result<()> {
        self.write(
            format_args!("copy {} {}", from.display(), to.display()),
            "copy",
            to,
            |state, to| {
                let from = files::absolute(&state.host.working_folder, from);
                state.files.copy(&from, &to)
            },
        )
    }

    fn set_executable(&self, path: &Path, executable: bool) -> Result<()> {
        self.write(
            format_args!("set_executable {} {executable}", path.display()),
            "change",
            path,
            |state, path| {
                if state.host.platform.operating_system == OperatingSystem::Windows {
                    if state.files.exists_following(&path) {
                        Ok(())
                    } else {
                        Err(Error::NotFound { path })
                    }
                } else {
                    state.files.change_executable(&path, executable)
                }
            },
        )
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf> {
        self.step(format_args!("read_link {}", path.display()), |state| {
            state
                .files
                .read_link(&files::absolute(&state.host.working_folder, path))
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn link(&self, target: &Path, path: &Path) -> Result<()> {
        self.write(
            format_args!("link {} {}", target.display(), path.display()),
            "link",
            path,
            |state, path| state.files.make_link(target, &path),
        )
    }

    fn look_below(&self, base: &Path, path: &Path) -> Result<Option<Found>> {
        self.step(
            format_args!("look_below {} {}", base.display(), path.display()),
            |state| {
                let base = files::absolute(&state.host.working_folder, base);
                state.files.look_below(&base, path)
            },
        )
        .unwrap_or_else(|| Err(refusal()))
    }

    fn read_below(
        &self,
        base: &Path,
        path: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        let found = self
            .step(
                format_args!("read_below {} {}", base.display(), path.display()),
                |state| {
                    let base = files::absolute(&state.host.working_folder, base);
                    state.files.file_below(&base, path)
                },
            )
            .unwrap_or_else(|| Err(refusal()))?;
        Ok(found.map(|(bytes, mode)| {
            give(&bytes, each);
            mode
        }))
    }

    fn copy_below(
        &self,
        base: &Path,
        path: &Path,
        to: &Path,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<u32>> {
        let found = self.write(
            format_args!(
                "copy_below {} {} {}",
                base.display(),
                path.display(),
                to.display()
            ),
            "write",
            to,
            |state, to| {
                let base = files::absolute(&state.host.working_folder, base);
                let Some((bytes, mode)) = state.files.file_below(&base, path)? else {
                    return Ok(None);
                };
                state.files.create_owned(&to, bytes.clone())?;
                Ok(Some((bytes, mode)))
            },
        )?;
        Ok(found.map(|(bytes, mode)| {
            give(&bytes, each);
            mode
        }))
    }

    fn create_private_folder(&self, path: &Path) -> Result<()> {
        self.write(
            format_args!("create_private_folder {}", path.display()),
            "create",
            path,
            |state, path| state.files.make_private_folder(&path),
        )
    }

    fn set_folder_mode_below(&self, base: &Path, path: &Path, mode: u32) -> Result<()> {
        self.write(
            format_args!(
                "set_folder_mode_below {} {} mode={mode:o}",
                base.display(),
                path.display()
            ),
            "write",
            &base.join(path),
            |state, _| {
                let base = files::absolute(&state.host.working_folder, base);
                state.files.set_folder_mode_below(&base, path, mode)
            },
        )
    }

    fn real_path(&self, path: &Path) -> Result<PathBuf> {
        self.step(format_args!("real_path {}", path.display()), |state| {
            let path = files::absolute(&state.host.working_folder, path);
            state.files.real_path(&path)
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn create_new_folder(&self, path: &Path) -> Result<Created> {
        self.write(
            format_args!("create_new_folder {}", path.display()),
            "create",
            path,
            |state, path| state.files.make_new_folder(&path),
        )
    }

    fn put_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        let what = match put {
            Put::File { from, mode } => format!("from {} mode={mode:o}", from.display()),
            Put::Link { target } => format!("link {}", target.display()),
        };
        self.write(
            format_args!("put_below {} {} {what}", base.display(), path.display()),
            "write",
            &base.join(path),
            |state, _| {
                let base = files::absolute(&state.host.working_folder, base);
                state.files.put_below(&base, path, put, /* replace */ true)
            },
        )
    }

    fn create_below(&self, base: &Path, path: &Path, put: Put<'_>) -> Result<()> {
        let what = match put {
            Put::File { from, mode } => format!("from {} mode={mode:o}", from.display()),
            Put::Link { target } => format!("link {}", target.display()),
        };
        self.write(
            format_args!("create_below {} {} {what}", base.display(), path.display()),
            "write",
            &base.join(path),
            |state, _| {
                let base = files::absolute(&state.host.working_folder, base);
                state.files.put_below(&base, path, put, /* replace */ false)
            },
        )
    }

    fn remove_below(&self, base: &Path, path: &Path) -> Result<()> {
        self.write(
            format_args!("remove_below {} {}", base.display(), path.display()),
            "remove",
            &base.join(path),
            |state, _| {
                let base = files::absolute(&state.host.working_folder, base);
                state.files.remove_below(&base, path)
            },
        )
    }

    fn spawn(&self, command: Command) -> Result<Box<dyn Child>> {
        let call = format!(
            "spawn {} {:?} in {}",
            command.program,
            command.arguments,
            command.folder.display()
        );
        self.step(format_args!("{call}"), |state| {
            let mut command = command;
            command.folder = files::absolute(&state.host.working_folder, &command.folder);
            state.spawn(command, &self.shared)
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn http(&self, request: Request) -> BoxFuture<'_, Result<Response>> {
        let call = format!(
            "http {} {} {}",
            request.method.as_str(),
            request.url,
            trace::bytes(&request.body)
        );
        let ticket = self.step(format_args!("{call}"), |state| state.send(request));
        Box::pin(Pending {
            sim: self,
            ticket,
            poll: State::poll_exchange,
        })
    }

    fn port_in_use(&self, port: u16) -> bool {
        self.step(format_args!("port_in_use {port}"), |state| {
            state.host.ports_in_use.contains(&port)
        })
        .unwrap_or_default()
    }

    fn program(&self) -> String {
        self.step(format_args!("program"), |state| state.host.program.clone())
            .unwrap_or_default()
    }

    fn arguments(&self) -> Vec<String> {
        self.step(format_args!("arguments"), |state| {
            state.host.arguments.clone()
        })
        .unwrap_or_default()
    }

    fn variable(&self, name: &str) -> Option<String> {
        self.step(format_args!("variable {name}"), |state| Variable {
            secret: trace::is_secret(name),
            value: state.host.variables.get(name).cloned(),
        })
        .and_then(|variable| variable.value)
    }

    fn variables(&self) -> Vec<(String, String)> {
        self.step(format_args!("variables"), |state| {
            Variables(
                state
                    .host
                    .variables
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect(),
            )
        })
        .map(|variables| variables.0)
        .unwrap_or_default()
    }

    fn platform(&self) -> Platform {
        self.step(format_args!("platform"), |state| state.host.platform)
            .unwrap_or(Platform {
                operating_system: OperatingSystem::Linux,
                architecture: Architecture::X86_64,
            })
    }

    fn processors(&self) -> usize {
        self.step(format_args!("processors"), |state| state.host.processors)
            .unwrap_or(1)
    }

    fn current_folder(&self) -> Result<PathBuf> {
        self.step(format_args!("current_folder"), |state| {
            Ok(state.host.working_folder.clone())
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn home_folder(&self) -> Result<PathBuf> {
        self.step(format_args!("home_folder"), |state| {
            Ok(state.host.home.clone())
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn terminal(&self) -> bool {
        self.step(format_args!("terminal"), |state| state.host.terminal)
            .unwrap_or_default()
    }

    fn read_line(&self) -> Result<Option<String>> {
        self.step(format_args!("read_line"), |state| {
            Ok(state.host.lines.pop_front())
        })
        .unwrap_or_else(|| Err(refusal()))
    }

    fn signal(&self) -> BoxFuture<'_, Signal> {
        let waiter = self.step(format_args!("signal"), |state| Waiter {
            id: state.signals.wait(),
        });
        Box::pin(SignalWait { sim: self, waiter })
    }
}

/// A waiter for a signal, as a trace shows it.
#[derive(Clone, Copy)]
struct Waiter {
    id: u64,
}

impl Describe for Waiter {
    fn describe(&self) -> String {
        format!("waits as signal waiter {}", self.id)
    }
}

/// A wait for a signal. A waiter of `None` means the process was killed
/// when it began, so it never ends.
struct SignalWait<'sim> {
    sim: &'sim Sim,
    waiter: Option<Waiter>,
}

impl Future for SignalWait<'_> {
    type Output = Signal;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Signal> {
        let Some(waiter) = self.waiter else {
            return Poll::Pending;
        };
        let mut state = self.sim.shared.state();
        let killed = state.killed;
        state.signals.poll(waiter.id, killed, context.waker())
    }
}

/// A wait dropped before a signal arrives no longer counts as listening.
impl Drop for SignalWait<'_> {
    fn drop(&mut self) {
        if let (Some(waiter), Ok(mut state)) = (self.waiter, self.sim.shared.state.lock()) {
            state.signals.forget(waiter.id);
        }
    }
}

/// A simulated wait (sleep or HTTP exchange). A ticket of `None` means the
/// process was killed when it began, so it never ends.
struct Pending<'sim, T> {
    sim: &'sim Sim,
    ticket: Option<Ticket>,
    poll: fn(&mut State, Ticket, &Waker) -> Poll<T>,
}

impl<T> Future for Pending<'_, T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let Some(ticket) = self.ticket else {
            return Poll::Pending;
        };
        let polled = (self.poll)(&mut self.sim.shared.state(), ticket, context.waker());
        if polled.is_ready() {
            self.get_mut().ticket = None;
        }
        polled
    }
}

/// A wait dropped before it ends is canceled so it neither moves the clock
/// nor delivers a reply.
impl<T> Drop for Pending<'_, T> {
    fn drop(&mut self) {
        if let (Some(ticket), Ok(mut state)) = (self.ticket, self.sim.shared.state.lock()) {
            state.cancel(ticket);
        }
    }
}

/// Gives `bytes` to `each` in two pieces, as a real read gives a file in
/// pieces.
fn give(bytes: &[u8], each: &mut dyn FnMut(&[u8])) {
    let (first, second) = bytes.split_at(bytes.len() / 2);
    for piece in [first, second] {
        if !piece.is_empty() {
            each(piece);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::time::Duration;

    use futures::future::{self, Either};

    use crate::clock::Instant;
    use crate::signal::Signal;
    use crate::sim::{Outcome, World};

    #[test]
    fn a_credential_variable_is_read_but_never_printed_in_the_trace() {
        let mut world = World::new(1);
        world.set_variable("GITHUB_TOKEN", "ghs_hidden");
        world.set_variable("HOME", "/home/ci");
        let (token, _) = world
            .run(async |sys| (sys.variable("GITHUB_TOKEN"), sys.variable("HOME")))
            .finished()
            .expect("the run is not killed");
        assert_eq!(token.as_deref(), Some("ghs_hidden"));
        let trace = world.trace().to_string();
        assert!(!trace.contains("ghs_hidden"), "{trace}");
        assert!(trace.contains("/home/ci"), "{trace}");
    }

    #[test]
    fn listing_the_variables_sorts_them_and_masks_credentials_in_the_trace() {
        let mut world = World::new(1);
        world.set_variable("PATH", "/usr/bin");
        world.set_variable("AWS_SECRET_ACCESS_KEY", "hidden-key");
        world.set_variable("HOME", "/home/ci");
        let variables = world
            .run(async |sys| sys.variables())
            .finished()
            .expect("the run is not killed");
        let names: Vec<&str> = variables.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["AWS_SECRET_ACCESS_KEY", "HOME", "PATH"]);
        let (_, secret) = &variables[0];
        assert_eq!(secret, "hidden-key");
        let trace = world.trace().to_string();
        assert!(!trace.contains("hidden-key"), "{trace}");
        assert!(trace.contains("PATH=\"/usr/bin\""), "{trace}");
    }

    #[test]
    fn a_signal_reaches_the_program_that_waits_for_it_when_it_is_sent() {
        let mut world = World::new(1);
        world.signal_after(Duration::from_secs(1), Signal::Terminate);
        let (signal, at) = world
            .run(async |sys| {
                let slept = pin!(sys.sleep(Duration::from_secs(60)));
                match future::select(slept, sys.signal()).await {
                    Either::Left(_) => panic!("the signal comes first"),
                    Either::Right((signal, _)) => (signal, sys.now()),
                }
            })
            .finished()
            .expect("a program that waits for the signal is not killed");
        assert_eq!(signal, Signal::Terminate);
        assert_eq!(
            at.duration_since(Instant::default()),
            Duration::from_secs(1)
        );
        let again = world.run(async |sys| {
            sys.sleep(Duration::from_secs(5)).await;
            sys.now()
        });
        assert_eq!(
            again
                .finished()
                .map(|now| now.duration_since(Instant::default())),
            Some(Duration::from_secs(5)),
            "a signal is sent to one run only"
        );
    }

    #[test]
    fn a_signal_nothing_waits_for_kills_the_process() {
        let mut world = World::new(2);
        world.signal_after(Duration::from_secs(1), Signal::Interrupt);
        let outcome = world.run(async |sys| sys.sleep(Duration::from_secs(60)).await);
        assert_eq!(outcome, Outcome::Killed);
        assert!(
            world
                .trace()
                .to_string()
                .contains("received SIGINT with nothing waiting"),
            "{}",
            world.trace()
        );
    }
}
