//! Simulated processes, as the program holds them.

use std::future;
use std::sync::Arc;

use crate::error::Result;
use crate::process::{Child, Chunk, Exit};
use crate::sim::state::Shared;
use crate::sys::BoxFuture;

/// A process that a simulated world started. It belongs to one run, and once
/// that run is over it has no more output and waiting for it fails.
pub(crate) struct SimChild {
    shared: Arc<Shared>,
    id: u64,
    run: u32,
    program: String,
}

impl SimChild {
    pub(crate) const fn new(shared: Arc<Shared>, id: u64, run: u32, program: String) -> Self {
        Self {
            shared,
            id,
            run,
            program,
        }
    }
}

impl Child for SimChild {
    fn next(&mut self) -> BoxFuture<'_, Option<Chunk>> {
        Box::pin(future::poll_fn(|context| {
            self.shared
                .state()
                .poll_next(self.id, self.run, context.waker())
        }))
    }

    fn wait(&mut self) -> BoxFuture<'_, Result<Exit>> {
        Box::pin(future::poll_fn(|context| {
            self.shared
                .state()
                .poll_wait(self.id, self.run, &self.program, context.waker())
        }))
    }

    fn stop(&mut self) -> Result<()> {
        let mut state = self.shared.state();
        if !state.proceed(&self.shared.trace) {
            return Ok(());
        }
        let wakers = state.stop_child(self.id, self.run);
        state.record(&self.shared.trace, format!("stop {} -> ok", self.id));
        drop(state);
        for waker in wakers {
            waker.wake();
        }
        Ok(())
    }
}

/// A process whose handle is dropped is forgotten, as if it were stopped,
/// so that its waits do not move the clock.
impl Drop for SimChild {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.abandon_child(self.id, self.run);
        }
    }
}
