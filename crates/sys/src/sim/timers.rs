//! Virtual timer queue and sleep table for the simulated world.

use std::collections::BTreeMap;
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::sim::split_mix::SplitMix;
use crate::sim::trace::Describe;

/// What a call that waits holds on to: the identifier of its slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ticket {
    pub(crate) id: u64,
}

impl Describe for Ticket {
    fn describe(&self) -> String {
        format!("waits as {}", self.id)
    }
}

/// One scheduled transition in the simulator.
#[derive(Clone, Copy)]
pub(crate) enum Event {
    Sleep(u64),
    Arrive(u64),
    Reply(u64),
    Output(u64),
    End(u64),
    Signal(u64),
}

impl Event {
    pub(crate) const fn ticket(self) -> u64 {
        match self {
            Self::Sleep(id)
            | Self::Arrive(id)
            | Self::Reply(id)
            | Self::Output(id)
            | Self::End(id)
            | Self::Signal(id) => id,
        }
    }
}

/// Scheduled simulation event waiting for the virtual clock to reach `deadline`.
struct Timer {
    deadline: Duration,
    event: Event,
}

/// Pending timers and ticket allocation for one run.
#[derive(Default)]
pub(crate) struct Timers {
    next_ticket: u64,
    pending: Vec<Timer>,
}

impl Timers {
    pub(crate) fn allocate(&mut self) -> u64 {
        self.next_ticket += 1;
        self.next_ticket
    }

    pub(crate) fn schedule_at(&mut self, clock: Duration, deadline: Duration, event: Event) {
        self.pending.push(Timer {
            deadline: deadline.max(clock),
            event,
        });
    }

    pub(crate) fn cancel(&mut self, id: u64) {
        self.pending.retain(|timer| timer.event.ticket() != id);
    }

    pub(crate) fn clear(&mut self) {
        self.pending.clear();
    }

    /// Pops the next due event, choosing uniformly among ties with `schedule`,
    /// and returns its deadline along with the event.
    pub(crate) fn pop_next(
        &mut self,
        clock: Duration,
        schedule: &mut SplitMix,
    ) -> Option<(Duration, Event)> {
        let earliest = self.pending.iter().map(|timer| timer.deadline).min()?;
        let now = clock.max(earliest);
        let due: Vec<usize> = (0..self.pending.len())
            .filter(|index| self.pending[*index].deadline <= now)
            .collect();
        let chosen = if due.len() > 1 {
            due[schedule.index(due.len())]
        } else {
            due[0]
        };
        let timer = self.pending.remove(chosen);
        Some((now, timer.event))
    }
}

/// State of one pending `Sys::sleep` future.
struct Sleeping {
    duration: Duration,
    done: bool,
    waker: Option<Waker>,
}

/// Active `Sys::sleep` calls for the current run.
#[derive(Default)]
pub(crate) struct Sleeps {
    entries: BTreeMap<u64, Sleeping>,
}

impl Sleeps {
    pub(crate) fn start(
        &mut self,
        clock: Duration,
        duration: Duration,
        timers: &mut Timers,
    ) -> Ticket {
        let id = timers.allocate();
        self.entries.insert(
            id,
            Sleeping {
                duration,
                done: false,
                waker: None,
            },
        );
        timers.schedule_at(clock, clock + duration, Event::Sleep(id));
        Ticket { id }
    }

    pub(crate) fn poll(&mut self, ticket: Ticket, killed: bool, waker: &Waker) -> Poll<()> {
        match self.entries.get_mut(&ticket.id) {
            Some(sleeping) if !killed => {
                if sleeping.done {
                    self.entries.remove(&ticket.id);
                    return Poll::Ready(());
                }
                sleeping.waker = Some(waker.clone());
                Poll::Pending
            }
            _ => Poll::Pending,
        }
    }

    pub(crate) fn wake(&mut self, id: u64, wakers: &mut Vec<Waker>) -> String {
        let sleeping = self
            .entries
            .get_mut(&id)
            .expect("a sleep's timer outlives it only until cancel");
        sleeping.done = true;
        wakers.extend(sleeping.waker.take());
        format!("slept {:?}", sleeping.duration)
    }

    pub(crate) fn cancel(&mut self, id: u64) {
        self.entries.remove(&id);
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}
