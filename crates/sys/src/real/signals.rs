//! The signals the system delivers to `urepo`, followed for
//! [`Sys::signal`](crate::Sys::signal).

use std::io;
use std::pin::pin;
use std::process;
use std::sync::Arc;

use futures::future::{self, Either};
use tokio::sync::watch;

use crate::signal::Signal;

/// What [`Sys::signal`](crate::Sys::signal) reads: the first signal that
/// asked `urepo` to stop, once one did.
pub(crate) type Received = Arc<watch::Sender<Option<Signal>>>;

/// Follows the signals until the process ends: the first is sent to
/// `received`, and a second ends the process at once with its exit status,
/// in case `urepo` does not stop in time.
///
/// Once this runs, a signal no longer ends the process by itself, so the
/// command waits for [`Sys::signal`](crate::Sys::signal) beside its work. It
/// must start inside a Tokio runtime.
///
/// # Errors
///
/// When the system refuses to deliver the signals; they then end the process
/// as they always do.
pub(crate) fn follow(received: Received) -> io::Result<impl Future<Output = ()> + Send> {
    let mut listener = Listener::new()?;
    Ok(async move {
        let first = listener.next().await;
        received.send_replace(Some(first));
        let second = listener.next().await;
        process::exit(i32::from(second.exit_status()));
    })
}

/// `SIGINT` and `SIGTERM`.
#[cfg(unix)]
struct Listener {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Listener {
    fn new() -> io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    async fn next(&mut self) -> Signal {
        let interrupt = pin!(self.interrupt.recv());
        let terminate = pin!(self.terminate.recv());
        match future::select(interrupt, terminate).await {
            Either::Left(_) => Signal::Interrupt,
            Either::Right(_) => Signal::Terminate,
        }
    }
}

/// Ctrl-C and Ctrl-Break.
#[cfg(windows)]
struct Listener {
    control_c: tokio::signal::windows::CtrlC,
    control_break: tokio::signal::windows::CtrlBreak,
}

#[cfg(windows)]
impl Listener {
    fn new() -> io::Result<Self> {
        Ok(Self {
            control_c: tokio::signal::windows::ctrl_c()?,
            control_break: tokio::signal::windows::ctrl_break()?,
        })
    }

    async fn next(&mut self) -> Signal {
        let control_c = pin!(self.control_c.recv());
        let control_break = pin!(self.control_break.recv());
        match future::select(control_c, control_break).await {
            Either::Left(_) => Signal::Interrupt,
            Either::Right(_) => Signal::Terminate,
        }
    }
}
