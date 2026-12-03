//! The signals a simulated world sends to the program it runs.

use std::collections::BTreeMap;
use std::task::{Poll, Waker};
use std::time::Duration;

use crate::signal::Signal;
use crate::sim::timers::{Event, Timers};

/// A signal a test planned for the next run, the one the run will receive,
/// the one it received, and the futures of [`Sys::signal`](crate::Sys::signal)
/// that wait for one.
#[derive(Default)]
pub(crate) struct Signals {
    planned: Option<(Duration, Signal)>,
    scheduled: Option<Signal>,
    received: Option<Signal>,
    waiting: BTreeMap<u64, Option<Waker>>,
    next_waiter: u64,
}

impl Signals {
    /// Sends `signal` to the next run once `after` has passed in it.
    pub(crate) const fn plan(&mut self, after: Duration, signal: Signal) {
        self.planned = Some((after, signal));
    }

    /// Schedules the planned signal in a run that starts at `clock`.
    pub(crate) fn begin_run(&mut self, clock: Duration, timers: &mut Timers) {
        self.received = None;
        self.waiting.clear();
        self.scheduled = self.planned.take().map(|(after, signal)| {
            let id = timers.allocate();
            timers.schedule_at(clock, clock + after, Event::Signal(id));
            signal
        });
    }

    /// A new waiter, whose number [`Signals::poll`] and [`Signals::forget`]
    /// take.
    pub(crate) fn wait(&mut self) -> u64 {
        self.next_waiter += 1;
        self.waiting.insert(self.next_waiter, None);
        self.next_waiter
    }

    pub(crate) fn poll(&mut self, waiter: u64, killed: bool, waker: &Waker) -> Poll<Signal> {
        match self.received {
            Some(signal) if !killed => {
                self.waiting.remove(&waiter);
                Poll::Ready(signal)
            }
            _ => {
                self.waiting.insert(waiter, Some(waker.clone()));
                Poll::Pending
            }
        }
    }

    /// Forgets a waiter whose future was dropped.
    pub(crate) fn forget(&mut self, waiter: u64) {
        self.waiting.remove(&waiter);
    }

    /// Delivers the planned signal: the waiters to wake, or `None` when
    /// nothing waits for one, which ends the process as a real signal would.
    pub(crate) fn deliver(&mut self) -> (Signal, Option<Vec<Waker>>) {
        let signal = self
            .scheduled
            .take()
            .expect("a signal's timer exists only while it is scheduled");
        if self.waiting.is_empty() {
            return (signal, None);
        }
        self.received = Some(signal);
        let wakers = self.waiting.values_mut().filter_map(Option::take).collect();
        (signal, Some(wakers))
    }
}
