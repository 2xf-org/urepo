//! What a key does in the full-screen view: a pure function from the state
//! of the view and a key to the next state and what to start.

use urepo_core::model::TaskAddress;

use crate::panes::{Document, Pane, TaskRow};

/// A key the view acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// The up arrow.
    Up,
    /// The down arrow.
    Down,
    /// The enter key.
    Enter,
    /// The tab key.
    Tab,
    /// The escape key.
    Escape,
    /// Control and C, which raw mode delivers as a key.
    Interrupt,
    /// A character.
    Char(char),
}

/// What the view does besides changing its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Nothing more.
    Nothing,
    /// Leave the view.
    Quit,
    /// Start a run of this task.
    Run(TaskAddress),
    /// Start a run of every stale task that has no `confirm`.
    RunStale,
}

/// Where the view is: the focused pane, the selected task, and how far each
/// pane is scrolled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct State {
    /// The pane the arrow keys act on.
    pub(crate) pane: Pane,
    /// The index of the selected task.
    pub(crate) selected: usize,
    /// The index of the first visible task row in the tasks pane.
    pub(crate) tasks_top: usize,
    /// How many lines the output is scrolled back from its last line; 0
    /// follows the output as it arrives.
    pub(crate) output_back: usize,
    /// How many lines the release pane is scrolled down from its first.
    pub(crate) release_down: usize,
    /// Whether the states of the tasks are being read.
    pub(crate) reading: bool,
}

impl State {
    /// The view as it opens: the first task selected, following its output.
    pub(crate) const fn new() -> Self {
        Self {
            pane: Pane::Tasks,
            selected: 0,
            tasks_top: 0,
            output_back: 0,
            release_down: 0,
            reading: false,
        }
    }

    /// The index of the selected task, or of the last one when the tasks
    /// became fewer.
    pub(crate) fn index(&self, document: &Document) -> usize {
        self.selected.min(document.tasks.len().saturating_sub(1))
    }

    /// The selected row.
    pub(crate) fn row<'document>(
        &self,
        document: &'document Document,
    ) -> Option<&'document TaskRow> {
        document.tasks.get(self.index(document))
    }
}

/// The state and the action that follow `key`.
///
/// Up and down, or `k` and `j`, select a task in the tasks pane and scroll
/// the output or the release pane in the others; `tab` moves to the next
/// pane; enter or `r` runs the selected task unless it has `confirm` or a
/// run is going on; `a` runs every stale task under the same two conditions;
/// `q`, escape and control-C leave.
pub(crate) fn press(state: &State, key: Key, document: &Document) -> (State, Action) {
    let mut next = state.clone();
    next.selected = state.index(document);
    let action = match key {
        Key::Up | Key::Char('k') => {
            step(&mut next, document, Way::Up);
            Action::Nothing
        }
        Key::Down | Key::Char('j') => {
            step(&mut next, document, Way::Down);
            Action::Nothing
        }
        Key::Tab => {
            next.pane = state.pane.next();
            Action::Nothing
        }
        Key::Enter | Key::Char('r') => run_selected(&next, document),
        Key::Char('a') => {
            if document.running() || document.startable_stale().is_empty() {
                Action::Nothing
            } else {
                Action::RunStale
            }
        }
        Key::Char('q') | Key::Escape | Key::Interrupt => Action::Quit,
        Key::Char(_) => Action::Nothing,
    };
    (next, action)
}

/// Which way an arrow key goes.
#[derive(Clone, Copy)]
enum Way {
    Up,
    Down,
}

/// Moves the selection or a scroll position one line.
fn step(state: &mut State, document: &Document, way: Way) {
    match (state.pane, way) {
        (Pane::Tasks, Way::Up) => {
            state.selected = state.selected.saturating_sub(1);
            state.output_back = 0;
        }
        (Pane::Tasks, Way::Down) => {
            state.selected = (state.selected + 1).min(document.tasks.len().saturating_sub(1));
            state.output_back = 0;
        }
        (Pane::Output, Way::Up) => {
            let lines = state.row(document).map_or(0, |row| row.output.len());
            state.output_back = (state.output_back + 1).min(lines.saturating_sub(1));
        }
        (Pane::Output, Way::Down) => state.output_back = state.output_back.saturating_sub(1),
        (Pane::Release, Way::Up) => state.release_down = state.release_down.saturating_sub(1),
        (Pane::Release, Way::Down) => {
            let lines = document.release_lines().len();
            state.release_down = (state.release_down + 1).min(lines.saturating_sub(1));
        }
    }
}

/// The action of enter on the selected task.
fn run_selected(state: &State, document: &Document) -> Action {
    match state.row(document) {
        Some(row) if !row.confirm && !document.running() => Action::Run(row.address().clone()),
        _ => Action::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use urepo_core::run::TaskState;

    use super::*;
    use crate::panes::fixture;

    const PANES: [Pane; 3] = [Pane::Tasks, Pane::Output, Pane::Release];

    const KEYS: [Key; 17] = [
        Key::Up,
        Key::Down,
        Key::Enter,
        Key::Tab,
        Key::Escape,
        Key::Interrupt,
        Key::Char('j'),
        Key::Char('k'),
        Key::Char('r'),
        Key::Char('a'),
        Key::Char('q'),
        Key::Char('x'),
        Key::Char('J'),
        Key::Char(' '),
        Key::Char('Q'),
        Key::Char('R'),
        Key::Char('A'),
    ];

    fn at(pane: Pane, selected: usize) -> State {
        State {
            pane,
            selected,
            ..State::new()
        }
    }

    #[test]
    fn every_key_in_every_pane_leaves_a_state_inside_the_document() {
        let document = fixture::document();
        for pane in PANES {
            for key in KEYS {
                let (next, _) = press(&at(pane, 1), key, &document);
                assert!(next.selected < document.tasks.len(), "{pane:?} {key:?}");
                assert_eq!(next.pane != pane, key == Key::Tab, "{pane:?} {key:?}");
            }
        }
    }

    #[test]
    fn only_q_escape_and_control_c_quit_in_every_pane() {
        let document = fixture::document();
        for pane in PANES {
            for key in KEYS {
                let (_, action) = press(&at(pane, 0), key, &document);
                let quits = matches!(key, Key::Char('q') | Key::Escape | Key::Interrupt);
                assert_eq!(action == Action::Quit, quits, "{pane:?} {key:?}");
            }
        }
    }

    #[test]
    fn up_and_down_and_k_and_j_select_and_stop_at_the_ends() {
        let document = fixture::document();
        for (key, from, to) in [
            (Key::Down, 0, 1),
            (Key::Char('j'), 0, 1),
            (Key::Down, 1, 1),
            (Key::Up, 1, 0),
            (Key::Char('k'), 1, 0),
            (Key::Up, 0, 0),
        ] {
            let (next, action) = press(&at(Pane::Tasks, from), key, &document);
            assert_eq!(
                (next.selected, action),
                (to, Action::Nothing),
                "{key:?} from {from}"
            );
        }
    }

    #[test]
    fn selecting_another_task_follows_its_output_again() {
        let document = fixture::document();
        let state = State {
            output_back: 3,
            ..at(Pane::Tasks, 0)
        };
        let (next, _) = press(&state, Key::Down, &document);
        assert_eq!(next.output_back, 0);
    }

    #[test]
    fn the_output_and_release_panes_scroll_instead_of_selecting() {
        let mut document = fixture::document();
        document.tasks[0].output = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let (up, _) = press(&at(Pane::Output, 0), Key::Up, &document);
        assert_eq!((up.selected, up.output_back), (0, 1));
        let (down, _) = press(&up, Key::Down, &document);
        assert_eq!(down.output_back, 0);
        let (top, _) = press(
            &State {
                output_back: 2,
                ..at(Pane::Output, 0)
            },
            Key::Up,
            &document,
        );
        assert_eq!(top.output_back, 2);
        let (below, _) = press(&at(Pane::Release, 0), Key::Down, &document);
        assert_eq!((below.selected, below.release_down), (0, 1));
        let (above, _) = press(&below, Key::Up, &document);
        assert_eq!(above.release_down, 0);
    }

    #[test]
    fn enter_and_r_run_the_selected_task() {
        let document = fixture::document();
        for key in [Key::Enter, Key::Char('r')] {
            let (_, action) = press(&at(Pane::Tasks, 1), key, &document);
            assert_eq!(action, Action::Run(fixture::address("hub/api:test")));
        }
    }

    #[test]
    fn a_task_with_a_confirmation_is_not_started_and_a_run_blocks_another() {
        let mut document = fixture::document();
        document.tasks.push(fixture::confirming("hub/api:deploy"));
        let (_, action) = press(&at(Pane::Tasks, 2), Key::Enter, &document);
        assert_eq!(action, Action::Nothing);
        document.begin_run();
        let (_, action) = press(&at(Pane::Tasks, 1), Key::Enter, &document);
        assert_eq!(action, Action::Nothing);
        let (_, action) = press(&at(Pane::Tasks, 1), Key::Char('a'), &document);
        assert_eq!(action, Action::Nothing);
    }

    #[test]
    fn a_runs_every_stale_task_and_does_nothing_when_none_is() {
        let mut document = fixture::document();
        let (_, action) = press(&at(Pane::Tasks, 0), Key::Char('a'), &document);
        assert_eq!(action, Action::RunStale);
        document.tasks[1].status.state = TaskState::Current;
        let (_, action) = press(&at(Pane::Tasks, 0), Key::Char('a'), &document);
        assert_eq!(action, Action::Nothing);
    }

    #[test]
    fn a_view_with_no_tasks_runs_nothing_and_selects_nothing() {
        let document = Document::new(Vec::new());
        for key in KEYS {
            let (next, action) = press(&State::new(), key, &document);
            assert_eq!(next.selected, 0, "{key:?}");
            assert!(matches!(action, Action::Nothing | Action::Quit), "{key:?}");
        }
    }
}
