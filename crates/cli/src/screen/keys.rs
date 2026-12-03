//! What a key does in the full-screen view: a pure function from the state
//! of the view and a key to the next state and what to start.

use urepo_core::model::TaskAddress;
use urepo_core::run::TaskState;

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
    /// The backspace key.
    Backspace,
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
    /// Start a run of these tasks: the listed ones that are stale and have
    /// no `confirm`.
    RunStale(Vec<TaskAddress>),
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
    /// The text an address must contain for its task to be listed; empty
    /// lists every task.
    pub(crate) filter: String,
    /// Whether characters go to `filter` instead of acting as keys.
    pub(crate) typing: bool,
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
            filter: String::new(),
            typing: false,
        }
    }

    /// The tasks the tasks pane lists: every one whose address contains
    /// `filter`.
    pub(crate) fn listed<'document>(
        &self,
        document: &'document Document,
    ) -> Vec<&'document TaskRow> {
        document
            .tasks
            .iter()
            .filter(|row| {
                self.filter.is_empty() || row.address().to_string().contains(&self.filter)
            })
            .collect()
    }

    /// The index of the selected task, or of the last one when the tasks
    /// became fewer.
    pub(crate) fn index(&self, document: &Document) -> usize {
        self.selected
            .min(self.listed(document).len().saturating_sub(1))
    }

    /// The selected row.
    pub(crate) fn row<'document>(
        &self,
        document: &'document Document,
    ) -> Option<&'document TaskRow> {
        self.listed(document).get(self.index(document)).copied()
    }
}

/// The state and the action that follow `key`.
///
/// Up and down, or `k` and `j`, select a task in the tasks pane and scroll
/// the output or the release pane in the others; `tab` moves to the next
/// pane; enter or `r` runs the selected task unless it has `confirm` or a
/// run is going on; `a` runs every listed stale task under the same two
/// conditions; `/` starts typing a filter, which enter keeps and escape
/// clears; escape with a filter clears it; `q`, escape and control-C leave.
pub(crate) fn press(state: &State, key: Key, document: &Document) -> (State, Action) {
    let mut next = state.clone();
    next.selected = state.index(document);
    if state.typing {
        match key {
            Key::Char(character) => {
                next.filter.push(character);
                next.selected = 0;
                return (next, Action::Nothing);
            }
            Key::Backspace => {
                next.filter.pop();
                next.selected = 0;
                return (next, Action::Nothing);
            }
            Key::Enter => {
                next.typing = false;
                return (next, Action::Nothing);
            }
            Key::Escape => {
                next.typing = false;
                next.filter.clear();
                next.selected = 0;
                return (next, Action::Nothing);
            }
            Key::Up | Key::Down | Key::Tab | Key::Interrupt => {}
        }
    }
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
            let stale = startable_stale(state, document);
            if document.running() || stale.is_empty() {
                Action::Nothing
            } else {
                Action::RunStale(stale)
            }
        }
        Key::Char('/') => {
            next.pane = Pane::Tasks;
            next.typing = true;
            Action::Nothing
        }
        Key::Escape if !state.filter.is_empty() => {
            next.filter.clear();
            next.selected = 0;
            Action::Nothing
        }
        Key::Char('q') | Key::Escape | Key::Interrupt => Action::Quit,
        Key::Char(_) | Key::Backspace => Action::Nothing,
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
            let listed = state.listed(document).len();
            state.selected = (state.selected + 1).min(listed.saturating_sub(1));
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

/// The listed tasks that are stale and have no `confirm`.
fn startable_stale(state: &State, document: &Document) -> Vec<TaskAddress> {
    state
        .listed(document)
        .into_iter()
        .filter(|row| row.state() == TaskState::Stale && !row.confirm)
        .map(|row| row.address().clone())
        .collect()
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
        document.tasks.push(fixture::confirming("hub/api:deploy"));
        let (_, action) = press(&at(Pane::Tasks, 0), Key::Char('a'), &document);
        assert_eq!(
            action,
            Action::RunStale(vec![fixture::address("hub/api:test")])
        );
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

    fn typed(document: &Document, keys: &[Key]) -> (State, Action) {
        let mut state = State::new();
        let mut action = Action::Nothing;
        for key in keys {
            (state, action) = press(&state, *key, document);
        }
        (state, action)
    }

    #[test]
    fn a_slash_filters_the_tasks_by_what_their_address_contains() {
        let document = fixture::document();
        let (state, action) = typed(
            &document,
            &[
                Key::Char('/'),
                Key::Char('t'),
                Key::Char('e'),
                Key::Char('s'),
            ],
        );
        assert_eq!(action, Action::Nothing);
        assert!(state.typing);
        let listed: Vec<String> = state
            .listed(&document)
            .iter()
            .map(|row| row.address().to_string())
            .collect();
        assert_eq!(listed, ["hub/api:test"]);
        assert_eq!(
            state.row(&document).map(|row| row.address().to_string()),
            Some("hub/api:test".to_owned())
        );
    }

    #[test]
    fn while_typing_q_and_letters_go_to_the_filter_and_backspace_takes_one_back() {
        let document = fixture::document();
        let (state, action) = typed(&document, &[Key::Char('/'), Key::Char('q'), Key::Char('a')]);
        assert_eq!((state.filter.as_str(), action), ("qa", Action::Nothing));
        let (state, _) = press(&state, Key::Backspace, &document);
        assert_eq!(state.filter, "q");
    }

    #[test]
    fn enter_keeps_the_filter_and_escape_clears_it_before_it_quits() {
        let document = fixture::document();
        let (kept, _) = typed(&document, &[Key::Char('/'), Key::Char('b'), Key::Enter]);
        assert_eq!((kept.filter.as_str(), kept.typing), ("b", false));
        let (cleared, action) = press(&kept, Key::Escape, &document);
        assert_eq!((cleared.filter.as_str(), action), ("", Action::Nothing));
        let (_, action) = press(&cleared, Key::Escape, &document);
        assert_eq!(action, Action::Quit);
        let (dropped, _) = typed(&document, &[Key::Char('/'), Key::Char('b'), Key::Escape]);
        assert_eq!((dropped.filter.as_str(), dropped.typing), ("", false));
    }

    #[test]
    fn a_runs_only_the_listed_stale_tasks() {
        let mut document = fixture::document();
        document
            .tasks
            .push(fixture::row("web:test", TaskState::Stale));
        let (state, _) = typed(&document, &[Key::Char('/'), Key::Char('w'), Key::Enter]);
        let (_, action) = press(&state, Key::Char('a'), &document);
        assert_eq!(action, Action::RunStale(vec![fixture::address("web:test")]));
    }

    #[test]
    fn a_filter_that_lists_nothing_selects_and_runs_nothing() {
        let document = fixture::document();
        let (state, _) = typed(&document, &[Key::Char('/'), Key::Char('z'), Key::Enter]);
        assert!(state.listed(&document).is_empty());
        for key in [Key::Down, Key::Up, Key::Enter, Key::Char('a')] {
            let (next, action) = press(&state, key, &document);
            assert_eq!((next.selected, action), (0, Action::Nothing), "{key:?}");
        }
    }
}
