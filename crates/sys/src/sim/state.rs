//! Everything a simulated world holds, and how its waits complete.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::clock::{Instant, Timestamp};
use crate::error::{Error, Result};
use crate::host::{Architecture, OperatingSystem, Platform};
use crate::http::{Request, Response};
use crate::process::{Child, Chunk, Command, Exit};
use crate::sim::faults::{Faults, Kill};
use crate::sim::files::Files;
use crate::sim::network::Network;
use crate::sim::processes::Processes;
use crate::sim::signals::Signals;
use crate::sim::split_mix::SplitMix;
use crate::sim::timers::{Event, Sleeps, Ticket, Timers};
use crate::sim::trace::{Step, Trace};

/// The state of a world, behind the locks that make it a `Sync` [`Sys`](crate::Sys).
///
/// The trace has its own lock, which is never held while a test's handler or
/// service runs, so that it can still be printed after one of them panics.
pub(crate) struct Shared {
    pub(crate) state: Mutex<State>,
    pub(crate) trace: Arc<Mutex<Trace>>,
}

impl Shared {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .expect("the world is usable only while no handler or service has panicked")
    }
}

/// The machine's answers about itself.
pub(crate) struct Host {
    pub(crate) program: String,
    pub(crate) arguments: Vec<String>,
    pub(crate) ports_in_use: BTreeSet<u16>,
    pub(crate) variables: BTreeMap<String, String>,
    pub(crate) platform: Platform,
    pub(crate) processors: usize,
    pub(crate) home: PathBuf,
    pub(crate) working_folder: PathBuf,
    pub(crate) terminal: bool,
    pub(crate) lines: VecDeque<String>,
}

/// How many calls a killed program may still make before the simulator
/// decides that it loops on the errors they return.
const MOST_REFUSALS: u32 = 100_000;

/// The wall clock of a new world: 2026-01-01T00:00:00Z.
const EPOCH: Timestamp = Timestamp::from_unix(Duration::from_secs(1_767_225_600));

/// What firing the next wait did.
pub(crate) enum Fired {
    /// It completed, and these futures can proceed.
    Woke(Vec<Waker>),
    /// The process was killed before it completed.
    Killed,
    /// Nothing waits.
    Idle,
}

/// The world itself: clocks, RNG streams, faults, host identity, files,
/// timers, network and child processes.
pub(crate) struct State {
    pub(crate) seed: u64,
    /// Orders ready waits, and draws latencies and durations.
    schedule: SplitMix,
    /// Decides faults, so that switching one on leaves the schedule alone.
    faulting: SplitMix,
    /// Answers [`Sys::random`](crate::Sys::random).
    pub(crate) random: SplitMix,
    /// The time since the world was built.
    clock: Duration,
    pub(crate) epoch: Timestamp,
    pub(crate) run: u32,
    run_start: Duration,
    pub(crate) killed: bool,
    refusals: u32,
    pub(crate) faults: Faults,
    pub(crate) files: Files,
    pub(crate) host: Host,
    pub(crate) network: Network,
    pub(crate) processes: Processes,
    timers: Timers,
    sleeps: Sleeps,
    pub(crate) signals: Signals,
}

impl State {
    pub(crate) fn new(seed: u64) -> Self {
        let mut streams = SplitMix::new(seed);
        let mut files = Files::default();
        files.now = EPOCH;
        Self {
            seed,
            schedule: SplitMix::new(streams.draw()),
            faulting: SplitMix::new(streams.draw()),
            random: SplitMix::new(streams.draw()),
            clock: Duration::ZERO,
            epoch: EPOCH,
            run: 0,
            run_start: Duration::ZERO,
            killed: false,
            refusals: 0,
            faults: Faults::NONE,
            files,
            host: Host {
                program: "urepo".to_owned(),
                arguments: Vec::new(),
                ports_in_use: BTreeSet::new(),
                variables: BTreeMap::new(),
                platform: Platform {
                    operating_system: OperatingSystem::Linux,
                    architecture: Architecture::X86_64,
                },
                processors: 4,
                home: PathBuf::from("/home/user"),
                working_folder: PathBuf::from("/work"),
                terminal: false,
                lines: VecDeque::new(),
            },
            network: Network::default(),
            processes: Processes::default(),
            timers: Timers::default(),
            sleeps: Sleeps::default(),
            signals: Signals::default(),
        }
    }

    pub(crate) fn wall(&self) -> Timestamp {
        Timestamp::from_unix(self.epoch.since_epoch() + self.clock)
    }

    pub(crate) fn instant(&self) -> Instant {
        Instant::from_elapsed(self.clock - self.run_start)
    }

    pub(crate) fn advance(&mut self, duration: Duration) {
        self.set_clock(self.clock + duration);
    }

    pub(crate) fn set_wall(&mut self, wall: Timestamp) {
        self.epoch = Timestamp::from_unix(wall.since_epoch().saturating_sub(self.clock));
        self.files.now = self.wall();
    }

    fn set_clock(&mut self, clock: Duration) {
        self.clock = clock;
        self.files.now = self.wall();
    }

    pub(crate) fn begin_run(&mut self) {
        self.run += 1;
        self.run_start = self.clock;
        self.killed = false;
        self.refusals = 0;
        self.signals.begin_run(self.clock, &mut self.timers);
    }

    /// Forgets every wait of the run that ended; its processes end with it.
    pub(crate) fn end_run(&mut self) {
        self.timers.clear();
        self.sleeps.clear();
        self.network.clear_exchanges();
        self.processes.clear_children();
    }

    /// Whether the program may take one more step. It kills the process
    /// first when the fault plan says this step is the one, and refuses
    /// every step after that.
    ///
    /// # Panics
    ///
    /// When a killed program keeps calling without ever waiting.
    pub(crate) fn proceed(&mut self, trace: &Mutex<Trace>) -> bool {
        if self.killed {
            self.refusals += 1;
            assert!(
                self.refusals < MOST_REFUSALS,
                "the program kept calling the world after it was killed, without waiting"
            );
            return false;
        }
        let mut trace = lock(trace);
        let kill = match self.faults.kill {
            Kill::Never => false,
            Kill::AtStep(step) => u64::try_from(trace.len()).is_ok_and(|len| len == step),
            Kill::Chance(chance) => self.faulting.happens(chance),
        };
        if kill {
            self.killed = true;
            trace.push(self.step("killed".to_owned()));
        }
        !kill
    }

    pub(crate) fn record(&self, trace: &Mutex<Trace>, text: String) {
        lock(trace).push(self.step(text));
    }

    fn step(&self, text: String) -> Step {
        Step {
            run: self.run,
            time: self.clock,
            text,
        }
    }

    /// Fails a call that writes a file, when the fault plan says so.
    pub(crate) fn write_fault(&mut self, action: &'static str, path: &Path) -> Result<()> {
        if self.faulting.happens(self.faults.write) {
            return Err(Error::File {
                action,
                path: path.to_path_buf(),
                reason: "input/output error (simulated)".to_owned(),
            });
        }
        Ok(())
    }

    /// Forgets a wait whose future was dropped before it completed.
    pub(crate) fn cancel(&mut self, ticket: Ticket) {
        self.timers.cancel(ticket.id);
        self.sleeps.cancel(ticket.id);
        self.network.cancel(ticket.id);
    }

    pub(crate) fn start_sleep(&mut self, duration: Duration) -> Ticket {
        self.sleeps.start(self.clock, duration, &mut self.timers)
    }

    pub(crate) fn poll_sleep(&mut self, ticket: Ticket, waker: &Waker) -> Poll<()> {
        self.sleeps.poll(ticket, self.killed, waker)
    }

    pub(crate) fn send(&mut self, request: Request) -> Ticket {
        self.network.send(
            request,
            self.clock,
            self.faults.reply,
            &mut self.faulting,
            &mut self.schedule,
            &mut self.timers,
        )
    }

    pub(crate) fn poll_exchange(
        &mut self,
        ticket: Ticket,
        waker: &Waker,
    ) -> Poll<Result<Response>> {
        self.network.poll(ticket, self.killed, waker)
    }

    pub(crate) fn spawn(
        &mut self,
        command: Command,
        shared: &Arc<Shared>,
    ) -> Result<Box<dyn Child>> {
        self.processes.spawn(
            command,
            self.run,
            self.clock,
            self.faults.process,
            &mut self.faulting,
            &mut self.schedule,
            &self.files,
            &mut self.timers,
            shared,
        )
    }

    pub(crate) fn poll_next(&mut self, id: u64, run: u32, waker: &Waker) -> Poll<Option<Chunk>> {
        self.processes
            .poll_next(id, run == self.run, self.killed, waker)
    }

    pub(crate) fn poll_wait(
        &mut self,
        id: u64,
        run: u32,
        program: &str,
        waker: &Waker,
    ) -> Poll<Result<Exit>> {
        self.processes
            .poll_wait(id, run == self.run, self.killed, program, waker)
    }

    pub(crate) fn stop_child(&mut self, id: u64, run: u32) -> Vec<Waker> {
        if run != self.run {
            return Vec::new();
        }
        self.processes.stop(id, &mut self.timers)
    }

    pub(crate) fn abandon_child(&mut self, id: u64, run: u32) {
        if run == self.run {
            self.processes.abandon(id, &mut self.timers);
        }
    }

    /// Completes the next wait, as the seed picks among those that are due,
    /// after moving the clock to the earliest deadline.
    pub(crate) fn fire(&mut self, trace: &Mutex<Trace>) -> Fired {
        let Some((now, event)) = self.timers.pop_next(self.clock, &mut self.schedule) else {
            return Fired::Idle;
        };
        self.set_clock(now);
        if !self.proceed(trace) {
            return Fired::Killed;
        }
        let mut wakers = Vec::new();
        let at = self.wall();
        let text = match event {
            Event::Sleep(id) => self.sleeps.wake(id, &mut wakers),
            Event::Arrive(id) => {
                self.network
                    .arrive(id, self.clock, at, &mut self.schedule, &mut self.timers)
            }
            Event::Reply(id) => self.network.reply(id, &mut wakers),
            Event::Output(id) => {
                self.processes
                    .output(id, self.clock, &mut self.timers, &mut wakers)
            }
            Event::End(id) => self.processes.end(id, &mut self.files, &mut wakers),
            Event::Signal(_) => match self.signals.deliver() {
                (signal, Some(woken)) => {
                    wakers.extend(woken);
                    format!("received {signal}")
                }
                (signal, None) => {
                    self.killed = true;
                    self.record(
                        trace,
                        format!("received {signal} with nothing waiting: killed"),
                    );
                    return Fired::Killed;
                }
            },
        };
        self.record(trace, text);
        Fired::Woke(wakers)
    }
}

fn lock(trace: &Mutex<Trace>) -> MutexGuard<'_, Trace> {
    trace
        .lock()
        .expect("the trace's lock is held only while a step is pushed, which cannot panic")
}
