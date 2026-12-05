//! Simulated child processes and registered process handlers.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::error::{Error, Result};
use crate::process::{Child, Chunk, Command, Exit, Output};
use crate::sim::behaviour::{Behaviour, Invocation, Made};
use crate::sim::child::SimChild;
use crate::sim::faults::Chance;
use crate::sim::files::{self, Files};
use crate::sim::split_mix::SplitMix;
use crate::sim::state::Shared;
use crate::sim::timers::{Event, Timers};
use crate::sim::trace::{self, Describe};

/// A test's process handler.
pub(crate) type Handler = Box<dyn FnMut(&Invocation<'_>) -> Option<Behaviour> + Send>;

/// A chunk of output and when it is written.
struct Timed {
    at: Duration,
    chunk: Chunk,
}

/// State of one spawned simulated child process, including scheduled output, writes, and exit.
struct Process {
    program: String,
    pending: VecDeque<Timed>,
    delivered: VecDeque<Chunk>,
    end: Duration,
    ending: Result<Exit>,
    writes: Vec<(PathBuf, Made)>,
    exit: Option<Result<Exit>>,
    next_waker: Option<Waker>,
    wait_waker: Option<Waker>,
}

/// Registered handlers and running child processes in the simulated world.
#[derive(Default)]
pub(crate) struct Processes {
    pub(crate) handlers: Vec<Handler>,
    children: BTreeMap<u64, Process>,
}

impl Processes {
    #[expect(
        clippy::too_many_arguments,
        reason = "spawning coordinates clock, RNG streams, files, timers and shared handle"
    )]
    pub(crate) fn spawn(
        &mut self,
        command: Command,
        run: u32,
        clock: Duration,
        process_fault: Chance,
        faulting: &mut SplitMix,
        schedule: &mut SplitMix,
        files: &Files,
        timers: &mut Timers,
        shared: &Arc<Shared>,
    ) -> Result<Box<dyn Child>> {
        let behaviour = self
            .behaviour(&command, files)
            .ok_or_else(|| Error::Process {
                program: command.program.clone(),
                reason: "not found on the PATH".to_owned(),
            })?;
        let id = timers.allocate();
        let lost = faulting.happens(process_fault);
        let duration = behaviour
            .duration
            .unwrap_or_else(|| schedule.millis(1, 500));
        let span = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        let chunks = if command.output == Output::Captured {
            behaviour.output
        } else {
            Vec::new()
        };
        let mut offsets: Vec<u64> = chunks.iter().map(|_| schedule.below(span + 1)).collect();
        offsets.sort_unstable();
        let mut pending: VecDeque<Timed> = offsets
            .into_iter()
            .zip(chunks)
            .map(|(offset, chunk)| Timed {
                at: clock + Duration::from_millis(offset),
                chunk,
            })
            .collect();
        let mut process = Process {
            program: command.program.clone(),
            pending: VecDeque::new(),
            delivered: VecDeque::new(),
            end: clock + duration,
            ending: Ok(behaviour.exit),
            writes: behaviour
                .writes
                .into_iter()
                .map(|(path, made)| (files::absolute(&command.folder, &path), made))
                .collect(),
            exit: None,
            next_waker: None,
            wait_waker: None,
        };
        if lost {
            pending.truncate(schedule.index(pending.len() + 1));
            process.end = clock + Duration::from_millis(schedule.below(span + 1));
            process.ending = Err(Error::Process {
                program: command.program.clone(),
                reason: "the process was lost".to_owned(),
            });
            process.writes.clear();
        }
        process.pending = pending;
        self.children.insert(id, process);
        self.schedule_next(id, clock, timers);
        Ok(Box::new(SimChild::new(
            Arc::clone(shared),
            id,
            run,
            command.program,
        )))
    }

    /// What a test's handlers say `command` does. An unhandled `sh -c`
    /// script fails as a shell does when its program is missing.
    fn behaviour(&mut self, command: &Command, files: &Files) -> Option<Behaviour> {
        let invocation = Invocation { command, files };
        for handler in &mut self.handlers {
            if let Some(behaviour) = handler(&invocation) {
                return Some(behaviour);
            }
        }
        let word = invocation
            .script()?
            .split_whitespace()
            .next()
            .unwrap_or_default();
        Some(Behaviour::exit(127).stderr(format!("sh: {word}: command not found\n")))
    }

    fn schedule_next(&self, id: u64, clock: Duration, timers: &mut Timers) {
        let Some(process) = self.children.get(&id) else {
            return;
        };
        let (deadline, event) = match process.pending.front() {
            Some(next) => (next.at, Event::Output(id)),
            None => (process.end, Event::End(id)),
        };
        timers.schedule_at(clock, deadline, event);
    }

    pub(crate) fn poll_next(
        &mut self,
        id: u64,
        same_run: bool,
        killed: bool,
        waker: &Waker,
    ) -> Poll<Option<Chunk>> {
        if !same_run {
            return Poll::Ready(None);
        }
        if killed {
            return Poll::Pending;
        }
        let Some(process) = self.children.get_mut(&id) else {
            return Poll::Ready(None);
        };
        if let Some(chunk) = process.delivered.pop_front() {
            return Poll::Ready(Some(chunk));
        }
        if process.exit.is_some() {
            return Poll::Ready(None);
        }
        process.next_waker = Some(waker.clone());
        Poll::Pending
    }

    pub(crate) fn poll_wait(
        &mut self,
        id: u64,
        same_run: bool,
        killed: bool,
        program: &str,
        waker: &Waker,
    ) -> Poll<Result<Exit>> {
        if killed && same_run {
            return Poll::Pending;
        }
        let Some(process) = self.children.get_mut(&id).filter(|_| same_run) else {
            return Poll::Ready(Err(Error::Process {
                program: program.to_owned(),
                reason: "the process ended with an earlier run".to_owned(),
            }));
        };
        if let Some(exit) = &process.exit {
            return Poll::Ready(exit.clone());
        }
        process.wait_waker = Some(waker.clone());
        Poll::Pending
    }

    /// Ends a process as a signal would: its pending output and its files
    /// never appear.
    pub(crate) fn stop(&mut self, id: u64, timers: &mut Timers) -> Vec<Waker> {
        timers.cancel(id);
        let Some(process) = self.children.get_mut(&id) else {
            return Vec::new();
        };
        if process.exit.is_some() {
            return Vec::new();
        }
        process.pending.clear();
        process.writes.clear();
        process.exit = Some(Ok(Exit { status: None }));
        process
            .next_waker
            .take()
            .into_iter()
            .chain(process.wait_waker.take())
            .collect()
    }

    /// Forgets a process whose handle was dropped.
    pub(crate) fn abandon(&mut self, id: u64, timers: &mut Timers) {
        timers.cancel(id);
        self.children.remove(&id);
    }

    pub(crate) fn output(
        &mut self,
        id: u64,
        clock: Duration,
        timers: &mut Timers,
        wakers: &mut Vec<Waker>,
    ) -> String {
        let process = self
            .children
            .get_mut(&id)
            .expect("a process's timer outlives it only until stop");
        let timed = process
            .pending
            .pop_front()
            .expect("an output timer has its chunk");
        let text = format!(
            "output {id} {:?} {}",
            timed.chunk.stream,
            trace::bytes(&timed.chunk.bytes)
        );
        process.delivered.push_back(timed.chunk);
        wakers.extend(process.next_waker.take());
        self.schedule_next(id, clock, timers);
        text
    }

    pub(crate) fn end(&mut self, id: u64, files: &mut Files, wakers: &mut Vec<Waker>) -> String {
        let process = self
            .children
            .get_mut(&id)
            .expect("a process's timer outlives it only until stop");
        let mut text = format!(
            "exit {id} {} -> {}",
            process.program,
            process.ending.describe()
        );
        for (path, made) in process.writes.drain(..) {
            let (done, described) = match made {
                Made::File(bytes) => {
                    let described = trace::bytes(&bytes);
                    (
                        files.put(&path, bytes),
                        format!("wrote {} {described}", path.display()),
                    )
                }
                Made::Link(target) => (
                    files.made_link(&target, &path),
                    format!("linked {} to {}", path.display(), target.display()),
                ),
            };
            match done {
                Ok(()) => text.push_str(&format!("; {described}")),
                Err(error) => text.push_str(&format!("; {error}")),
            }
        }
        process.exit = Some(process.ending.clone());
        wakers.extend(process.next_waker.take());
        wakers.extend(process.wait_waker.take());
        text
    }

    pub(crate) fn clear_children(&mut self) {
        self.children.clear();
    }
}
