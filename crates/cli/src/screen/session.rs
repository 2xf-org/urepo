//! The full-screen view's loop: keys, the scheduler's progress, the release
//! status and a redraw tick, all futures polled together on one task.

use std::time::Duration;

use futures::future::{Fuse, FutureExt as _, LocalBoxFuture};
use futures::stream::{Stream, StreamExt as _};
use ratatui::backend::Backend;
use ratatui::{DefaultTerminal, Terminal};
use urepo_core::Error;
use urepo_core::run::{Scheduler, TaskRunRequest, TaskRunView};
use urepo_sys::{Overlay, Sys};

use crate::context::Context;
use crate::exit::Exit;
use crate::panes::{self, Document, Recorder, ReleasePane, TaskRow};
use crate::screen::draw;
use crate::screen::keys::{self, Action, Key, State};
use crate::screen::terminal_keys;
use crate::view::Report;

/// How often the view redraws while nothing else happens, so that the output
/// of a running task shows without a key.
const TICK: Duration = Duration::from_millis(100);

/// Opens the full-screen view over the tasks of the folder, and returns when
/// the person leaves.
///
/// # Errors
///
/// When the tasks cannot be listed or the terminal cannot be drawn on.
#[expect(
    clippy::disallowed_methods,
    reason = "the command draws the full screen itself, the one exception to the seam"
)]
pub(crate) async fn run(context: &Context<'_>) -> anyhow::Result<Report> {
    let scheduler = context.scheduler().await?;
    let recorder = Recorder::new(Document::new(Vec::new()));
    let mut screen = Screen {
        terminal: ratatui::try_init()?,
    };
    let left = follow(
        &mut screen.terminal,
        terminal_keys::stream(),
        context,
        scheduler,
        &recorder,
    )
    .await;
    drop(screen);
    left?;
    Ok(Report {
        body: String::new(),
        exit: Exit::SUCCESS,
        silent: true,
    })
}

/// The terminal in the full-screen mode, which is restored when it is
/// dropped, however the view ends.
struct Screen {
    terminal: DefaultTerminal,
}

impl Drop for Screen {
    #[expect(
        clippy::disallowed_methods,
        reason = "the command draws the full screen itself, the one exception to the seam"
    )]
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// What can happen while the view is open.
enum Event {
    Key(Option<Key>),
    Ended(Result<TaskRunView, Error>),
    Reloaded(Result<Vec<TaskRow>, Error>),
    Release(ReleasePane),
    Tick,
}

/// Draws the document on `terminal` and reacts to `keys` until the person
/// leaves or the keys end. The states of the tasks are read again first, so
/// the view is drawn before they arrive.
///
/// The keys, the run the person started, the reload of the states after it,
/// the release status and a tick that redraws are futures polled together
/// here, so that waiting for a key never stops the scheduler and the
/// scheduler never stops the keys.
pub(crate) async fn follow<B: Backend>(
    terminal: &mut Terminal<B>,
    mut keys: impl Stream<Item = Key> + Unpin,
    context: &Context<'_>,
    scheduler: Scheduler<'_>,
    recorder: &Recorder,
) -> anyhow::Result<()> {
    let sys = context.sys();
    // The view owns the keyboard, so a task with `confirm` fails with the
    // reason the core gives for a missing terminal instead of reading keys.
    let unattended = Overlay::new(sys).unattended();
    let unattended: &dyn Sys = &unattended;
    let mut state = State::new();
    let mut run: Fuse<LocalBoxFuture<'_, Result<TaskRunView, Error>>> = Fuse::terminated();
    let mut reload: Fuse<LocalBoxFuture<'_, Result<Vec<TaskRow>, Error>>> =
        panes::states(&scheduler, sys, context.folder())
            .boxed_local()
            .fuse();
    state.reading = true;
    let mut release = panes::release(context.session()).boxed_local().fuse();
    loop {
        terminal
            .draw(|frame| recorder.with(|document| draw::draw(frame, document, &mut state)))
            .map_err(|error| anyhow::anyhow!("cannot draw the screen: {error}"))?;
        let mut tick = sys.sleep(TICK).fuse();
        let event = futures::select! {
            key = keys.next().fuse() => Event::Key(key),
            ended = run => Event::Ended(ended),
            rows = reload => Event::Reloaded(rows),
            pane = release => Event::Release(pane),
            () = tick => Event::Tick,
        };
        match event {
            Event::Key(None) => return Ok(()),
            Event::Key(Some(key)) => {
                let (next, action) = recorder.with(|document| keys::press(&state, key, document));
                state = next;
                let tasks = match action {
                    Action::Nothing => Vec::new(),
                    Action::Quit => return Ok(()),
                    Action::Run(task) => vec![task],
                    Action::RunStale => recorder.with(|document| document.startable_stale()),
                };
                if !tasks.is_empty() {
                    // Drop any in-flight reload from the previous run so stale
                    // states cannot overwrite the newly running tasks.
                    reload = Fuse::terminated();
                    state.reading = false;
                    recorder.with(Document::begin_run);
                    run = async move {
                        scheduler
                            .run(unattended, &tasks, &TaskRunRequest::default(), recorder)
                            .await
                    }
                    .boxed_local()
                    .fuse();
                }
            }
            Event::Ended(ended) => {
                recorder.with(|document| {
                    document.end_run(ended.as_ref().map_err(|error| format!("{error:#}")));
                });
                reload = panes::states(&scheduler, sys, context.folder())
                    .boxed_local()
                    .fuse();
                state.reading = true;
            }
            Event::Reloaded(Ok(rows)) => {
                state.reading = false;
                recorder.with(|document| document.reload(rows));
            }
            Event::Reloaded(Err(error)) => {
                state.reading = false;
                recorder.with(|document| document.problem = Some(format!("{error:#}")));
            }
            Event::Release(pane) => recorder.with(|document| document.set_release(pane)),
            Event::Tick => {}
        }
    }
}
