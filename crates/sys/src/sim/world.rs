//! A simulated world, and the executor that runs a program in it.

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use crate::clock::Timestamp;
#[cfg(doc)]
use crate::error::Error;
use crate::host::Platform;
use crate::signal::Signal;
use crate::sim::behaviour::{Behaviour, Invocation};
use crate::sim::faults::Faults;
use crate::sim::files::Files;
use crate::sim::machine::Sim;
use crate::sim::service::Service;
use crate::sim::state::{Fired, Shared, State};
use crate::sim::trace::Trace;
use crate::sys::Sys;

/// A machine and the services it reaches, simulated from one seed.
///
/// It outlives a run: a test builds it, runs a program in it, can kill that
/// run, and runs again on the same files, as a machine that restarts. The
/// seed fixes the clock, the order in which waits complete, every latency
/// and duration, and every fault.
///
/// A new world is a Linux x86-64 machine with four processors, the home
/// folder `/home/user`, the working folder `/work`, no variables, no
/// terminal, no files, no faults, and a wall clock at
/// 2026-01-01T00:00:00Z.
pub struct World {
    shared: Arc<Shared>,
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    /// The program returned this value.
    Finished(T),
    /// The process was killed, and its future dropped, at a step of the
    /// fault plan.
    Killed,
}

impl<T> Outcome<T> {
    /// The value of a finished run.
    pub fn finished(self) -> Option<T> {
        match self {
            Self::Finished(value) => Some(value),
            Self::Killed => None,
        }
    }
}

/// Records that a future asked to be polled again.
#[derive(Default)]
struct Wakeup {
    woken: AtomicBool,
}

impl Wake for Wakeup {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::Relaxed);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.woken.store(true, Ordering::Relaxed);
    }
}

impl World {
    /// A new world driven by `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        let shared = Shared {
            state: Mutex::new(State::new(seed)),
            trace: Arc::new(Mutex::new(Trace::default())),
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    /// The seed that drives this world.
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.shared.state().seed
    }

    /// The files, as the last run left them.
    pub fn files(&mut self) -> &Files {
        &self.state().files
    }

    /// The files, to set up before a run.
    pub fn files_mut(&mut self) -> &mut Files {
        &mut self.state().files
    }

    /// A copy of every step the world took so far, across its runs.
    #[must_use]
    pub fn trace(&self) -> Trace {
        self.shared
            .trace
            .lock()
            .map(|trace| trace.clone())
            .unwrap_or_default()
    }

    /// Sets the name that the command was started by, which is `urepo`
    /// until it is set.
    pub fn set_program(&mut self, program: impl Into<String>) {
        self.state().host.program = program.into();
    }

    /// Sets the arguments the command was started with.
    pub fn set_arguments(&mut self, arguments: &[&str]) {
        self.state().host.arguments = arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect();
    }

    /// Makes another program hold the TCP port `port`.
    pub fn hold_port(&mut self, port: u16) {
        self.state().host.ports_in_use.insert(port);
    }

    /// Sets a variable of the caller.
    pub fn set_variable(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.state()
            .host
            .variables
            .insert(name.into(), value.into());
    }

    /// Sets the operating system and processor.
    pub fn set_platform(&mut self, platform: Platform) {
        self.state().host.platform = platform;
    }

    /// Sets how many processors the machine has.
    pub fn set_processors(&mut self, processors: usize) {
        self.state().host.processors = processors;
    }

    /// Sets the user's home folder.
    pub fn set_home_folder(&mut self, folder: impl Into<PathBuf>) {
        self.state().host.home = folder.into();
    }

    /// Sets the folder the command is started in, which relative paths are
    /// taken from.
    pub fn set_working_folder(&mut self, folder: impl Into<PathBuf>) {
        self.state().host.working_folder = folder.into();
    }

    /// Puts a person at a terminal, who types `lines` in order when asked.
    pub fn attach_terminal(&mut self, lines: impl IntoIterator<Item = impl Into<String>>) {
        let host = &mut self.state().host;
        host.terminal = true;
        host.lines = lines
            .into_iter()
            .map(Into::into)
            .collect::<VecDeque<String>>();
    }

    /// Sets the wall clock to `wall` now.
    pub fn set_wall(&mut self, wall: Timestamp) {
        self.state().set_wall(wall);
    }

    /// Lets `duration` pass, as between two runs.
    pub fn advance(&mut self, duration: Duration) {
        self.state().advance(duration);
    }

    /// Sends `signal` to the program of the next run once `after` has passed
    /// in it, unless the run ended before. When nothing waits for it with
    /// [`Sys::signal`], the process is killed, as a real signal ends it.
    pub fn signal_after(&mut self, after: Duration, signal: Signal) {
        self.state().signals.plan(after, signal);
    }

    /// Sets the faults that the next runs inject.
    pub fn set_faults(&mut self, faults: Faults) {
        self.state().faults = faults;
    }

    /// Adds a process handler. When the program starts a process, the
    /// handlers are asked in the order they were added, and the first that
    /// returns a [`Behaviour`] decides what the process does. A command no
    /// handler takes fails as a missing program does: `sh -c` exits with
    /// status 127, and any other program does not start.
    pub fn process(
        &mut self,
        handler: impl FnMut(&Invocation<'_>) -> Option<Behaviour> + Send + 'static,
    ) {
        self.state().processes.handlers.push(Box::new(handler));
    }

    /// Makes `service` answer every request whose URL starts with `prefix`.
    /// The longest matching prefix wins; a request that none matches gets a
    /// network error.
    pub fn serve(&mut self, prefix: impl Into<String>, service: impl Service) {
        self.state().network.serve(prefix.into(), Box::new(service));
    }

    /// The service served at exactly `prefix`, when it is an `S`.
    pub fn service_mut<S: Service>(&mut self, prefix: &str) -> Option<&mut S> {
        self.state().network.service_mut(prefix)
    }

    /// Runs `program` until it returns or the fault plan kills it.
    ///
    /// The program's future is the only one polled, and no thread is started.
    /// Time passes only when it waits: the clock then jumps to the earliest
    /// pending deadline, and the seed picks which of the waits due at that
    /// time completes first.
    ///
    /// Once the process is killed, every call fails with [`Error::Host`] and
    /// every wait stays pending, until the program yields and its future is
    /// dropped. The program must not return a process handle: a process ends
    /// with its run.
    ///
    /// # Panics
    ///
    /// When the program waits for something that never happens, such as a
    /// reply that a fault lost, with nothing else pending.
    pub fn run<T>(&mut self, program: impl AsyncFnOnce(&dyn Sys) -> T) -> Outcome<T> {
        self.state().begin_run();
        let sim = Sim::new(Arc::clone(&self.shared));
        let wakeup = Arc::new(Wakeup::default());
        let waker = Waker::from(Arc::clone(&wakeup));
        let mut context = Context::from_waker(&waker);
        let outcome = {
            let mut future = pin!(program(&sim));
            loop {
                let polled = future.as_mut().poll(&mut context);
                if sim.killed() {
                    break Outcome::Killed;
                }
                if let Poll::Ready(value) = polled {
                    break Outcome::Finished(value);
                }
                if wakeup.woken.swap(false, Ordering::Relaxed) {
                    continue;
                }
                match sim.fire() {
                    Fired::Woke(_) => {}
                    Fired::Killed => break Outcome::Killed,
                    Fired::Idle => panic!(
                        "the program waits for something that never happens; the trace so far:\n{}",
                        self.trace()
                    ),
                }
            }
        };
        drop(sim);
        self.state().end_run();
        outcome
    }

    /// The trace, shared with a harness that prints it when a test fails.
    pub(crate) fn shared_trace(&self) -> Arc<Mutex<Trace>> {
        Arc::clone(&self.shared.trace)
    }

    fn state(&mut self) -> &mut State {
        Arc::get_mut(&mut self.shared)
            .expect("no process handle outlives the run that started it")
            .state
            .get_mut()
            .expect("the world is usable only while no handler or service has panicked")
    }
}
