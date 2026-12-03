//! Drawing the three panes and the footer from the document.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Paragraph};
use urepo_core::run::{RunOutcome, TaskState};

use crate::panes::{Document, Pane, RunState, TaskRow};
use crate::screen::keys::State;

/// The one accent: the selected task, drawn bold and in this colour.
const ACCENT: Color = Color::Cyan;

/// The one other colour: a task that failed or was blocked.
const FAILURE: Color = Color::Red;

/// The keys, as the footer lists them.
const KEYS: &str = "up/down select  enter run  a run stale  / filter  tab pane  q quit";

/// The keys while a filter is typed, as the footer lists them.
const TYPING_KEYS: &str = "type to filter  enter keep  esc clear";

/// Draws the whole view: the tasks and their output side by side above the
/// release status, and the footer under them. The release pane is as tall as
/// its lines, up to two fifths of the screen.
pub(crate) fn draw(frame: &mut Frame<'_>, document: &Document, state: &mut State) {
    let [body, footer_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(frame.area());
    let release_height = u16::try_from(document.release_lines().len() + 2)
        .unwrap_or(u16::MAX)
        .min(body.height.saturating_mul(2) / 5);
    let [top, release_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(release_height)]).areas(body);
    let [tasks_area, output_area] =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(top);
    tasks(frame, tasks_area, document, state);
    output(frame, output_area, document, state);
    release(frame, release_area, document, state);
    frame.render_widget(Paragraph::new(footer(document, state)), footer_area);
}

/// A pane's border and title; the focused pane's title is in brackets and
/// bold, so that focus shows without colour.
fn pane(state: &State, which: Pane, title: &str) -> Block<'static> {
    if state.pane == which {
        Block::bordered()
            .border_type(BorderType::Plain)
            .title(format!("[{title}]"))
            .title_style(Style::new().add_modifier(Modifier::BOLD))
    } else {
        Block::bordered()
            .border_type(BorderType::Plain)
            .title(format!(" {title} "))
    }
}

/// The listed tasks, each with its state; the selected one has a `>` and the
/// accent. A filter shows in the title with how many tasks it lists.
fn tasks(frame: &mut Frame<'_>, area: Rect, document: &Document, state: &mut State) {
    let listed = state.listed(document);
    let title = if state.filter.is_empty() && !state.typing {
        Pane::Tasks.title().to_owned()
    } else {
        format!(
            "{} /{} ({} of {})",
            Pane::Tasks.title(),
            state.filter,
            listed.len(),
            document.tasks.len()
        )
    };
    let block = pane(state, Pane::Tasks, &title);
    let inner = block.inner(area);
    let height = usize::from(inner.height);
    let selected = state.index(document);
    let first = adjust_viewport(state.tasks_top, selected, height, listed.len());
    state.tasks_top = first;
    let addresses: Vec<String> = listed.iter().map(|row| row.address().to_string()).collect();
    let words = listed
        .iter()
        .map(|row| row.word().len())
        .max()
        .unwrap_or_default();
    // The marker and two spaces of gaps leave the rest to the address.
    let room = usize::from(inner.width).saturating_sub(words + 4);
    let width = addresses
        .iter()
        .map(|address| address.chars().count())
        .max()
        .unwrap_or_default()
        .min(room);
    let lines: Vec<Line<'_>> = if listed.is_empty() {
        vec![Line::from(if state.reading {
            "reading the tasks"
        } else if document.tasks.is_empty() {
            "no tasks here"
        } else {
            "no task matches the filter"
        })]
    } else {
        listed
            .iter()
            .zip(&addresses)
            .enumerate()
            .skip(first)
            .take(height)
            .map(|(index, (row, address))| task_line(row, address, index == selected, width))
            .collect()
    };
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// Keeps `selected` inside the visible window `[top, top + height)` without
/// scrolling unnecessarily when moving back up inside the viewport, and clamps
/// `top` when the list shrinks or the terminal grows.
fn adjust_viewport(top: usize, selected: usize, height: usize, len: usize) -> usize {
    if height == 0 {
        return 0;
    }
    let clamped = top.min(len.saturating_sub(height));
    if selected < clamped {
        selected
    } else if selected >= clamped + height {
        selected + 1 - height
    } else {
        clamped
    }
}

/// One row: its marker, address, and the word for its state. An address
/// longer than `width` loses its start to `…`, so the state stays in view.
fn task_line(row: &TaskRow, address: &str, selected: bool, width: usize) -> Line<'static> {
    let marker = if selected { '>' } else { ' ' };
    let address = fitted(address, width);
    let text = format!("{marker} {address:<width$}  {}", row.word());
    let mut style = Style::new();
    if !row.running && matches!(row.state(), TaskState::Failed | TaskState::Blocked) {
        style = style.fg(FAILURE);
    }
    if selected {
        style = style.add_modifier(Modifier::BOLD);
        if style.fg.is_none() {
            style = style.fg(ACCENT);
        }
    }
    Line::styled(text, style)
}

/// `address` in at most `width` characters, keeping its end.
fn fitted(address: &str, width: usize) -> String {
    let length = address.chars().count();
    if length <= width {
        return address.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let kept: String = address.chars().skip(length + 1 - width).collect();
    format!("…{kept}")
}

/// The output of the selected task, ending at its last line unless scrolled.
fn output(frame: &mut Frame<'_>, area: Rect, document: &Document, state: &State) {
    let row = state.row(document);
    let title = row.map_or_else(
        || Pane::Output.title().to_owned(),
        |row| format!("{}: {}", Pane::Output.title(), row.address()),
    );
    let block = pane(state, Pane::Output, &title);
    let height = usize::from(block.inner(area).height);
    let lines: Vec<Line<'_>> = match row {
        Some(row) if !row.output.is_empty() => {
            let end = row.output.len().saturating_sub(state.output_back);
            let start = end.saturating_sub(height);
            row.output[start..end]
                .iter()
                .map(|line| Line::from(line.as_str()))
                .collect()
        }
        _ => vec![Line::from("no output yet")],
    };
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The release status of every project, or the line that says why it is not
/// shown.
fn release(frame: &mut Frame<'_>, area: Rect, document: &Document, state: &State) {
    let block = pane(state, Pane::Release, Pane::Release.title());
    let height = usize::from(block.inner(area).height);
    let raw = document.release_lines();
    let skip = state.release_down.min(raw.len().saturating_sub(height));
    let lines: Vec<Line<'_>> = raw
        .iter()
        .skip(skip)
        .map(|line| Line::from(line.as_str()))
        .collect();
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The footer's one line: what is going on and what the selected task
/// allows, then the keys.
pub(crate) fn footer(document: &Document, state: &State) -> String {
    let mut parts = Vec::new();
    if let Some(problem) = &document.problem {
        parts.push(problem.clone());
    }
    if state.reading {
        parts.push("reading the states of the tasks".to_owned());
    }
    match document.run {
        RunState::Idle => {}
        RunState::Running => parts.push("running".to_owned()),
        RunState::Finished {
            outcome: RunOutcome::Succeeded,
        } => parts.push("last run succeeded".to_owned()),
        RunState::Finished {
            outcome: RunOutcome::Failed,
        } => parts.push("last run failed".to_owned()),
    }
    if state.row(document).is_some_and(|row| row.confirm) {
        parts.push("this task needs a confirmation: run it with urepo task run".to_owned());
    }
    parts.push(if state.typing { TYPING_KEYS } else { KEYS }.to_owned());
    parts.join(" | ")
}

/// The screen's text, one string per row, with no style.
#[cfg(test)]
pub(crate) fn buffer_lines(buffer: &ratatui::buffer::Buffer) -> Vec<String> {
    let width = usize::from(buffer.area.width);
    buffer
        .content()
        .chunks(width)
        .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
        .collect()
}

/// The screen's text joined with line breaks.
#[cfg(test)]
pub(crate) fn buffer_text(buffer: &ratatui::buffer::Buffer) -> String {
    buffer_lines(buffer).join("\n")
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use urepo_core::run::TaskState;

    use super::*;
    use crate::panes::{ReleasePane, fixture};

    fn render(document: &Document, state: &State) -> Buffer {
        let mut state = state.clone();
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal
            .draw(|frame| draw(frame, document, &mut state))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    fn screen(document: &Document, state: &State) -> String {
        buffer_text(&render(document, state))
    }

    fn row_with<'screen>(screen: &'screen str, text: &str) -> &'screen str {
        screen
            .lines()
            .find(|line| line.contains(text))
            .unwrap_or_else(|| panic!("no row has {text:?} in\n{screen}"))
    }

    #[test]
    fn the_tasks_pane_lists_each_task_with_its_state_and_marks_the_selected_one() {
        let document = fixture::document();
        let selected = State {
            selected: 1,
            ..State::new()
        };
        let drawn = screen(&document, &selected);
        assert!(row_with(&drawn, "hub/api:build").contains("  hub/api:build  current"));
        assert!(row_with(&drawn, "> hub/api:test").contains("> hub/api:test   stale"));
    }

    #[test]
    fn a_running_task_says_running_in_place_of_its_state() {
        let mut document = fixture::document();
        document.tasks[1].running = true;
        let drawn = screen(&document, &State::new());
        assert!(row_with(&drawn, "hub/api:test   running").contains("  hub/api:test   running"));
    }

    #[test]
    fn a_failed_task_is_red_and_says_failed_so_that_colour_is_not_needed() {
        let mut document = fixture::document();
        document.tasks[0].status.state = TaskState::Failed;
        let buffer = render(
            &document,
            &State {
                selected: 1,
                ..State::new()
            },
        );
        let width = usize::from(buffer.area.width);
        let drawn = buffer_lines(&buffer);
        let index = drawn
            .iter()
            .position(|line| line.contains("hub/api:build"))
            .unwrap();
        assert!(drawn[index].contains("hub/api:build  failed"));
        let cell = &buffer.content()[index * width + drawn[index].find("hub/api:build").unwrap()];
        assert_eq!(cell.fg, FAILURE);
    }

    #[test]
    fn a_rerunning_failed_task_is_not_drawn_red() {
        let mut document = fixture::document();
        document.tasks[0].status.state = TaskState::Failed;
        document.tasks[0].running = true;
        let buffer = render(
            &document,
            &State {
                selected: 1,
                ..State::new()
            },
        );
        let width = usize::from(buffer.area.width);
        let drawn = buffer_lines(&buffer);
        let index = drawn
            .iter()
            .position(|line| line.contains("hub/api:build"))
            .unwrap();
        let cell = &buffer.content()[index * width + drawn[index].find("hub/api:build").unwrap()];
        assert_ne!(cell.fg, FAILURE);
    }

    #[test]
    fn a_long_address_loses_its_start_so_that_the_state_stays_in_view() {
        let mut document = fixture::document();
        let long = "platform/apps/service/delivery/internal/handlers:format";
        document.tasks[0] = fixture::row(long, TaskState::Stale);
        let drawn = screen(&document, &State::new());
        let row = row_with(&drawn, "handlers:format");
        assert!(row.contains("…"), "{row}");
        assert!(row.contains("handlers:format  stale"), "{row}");
        assert!(!row.contains("platform/apps"), "{row}");
    }

    #[test]
    fn a_filter_lists_the_matching_tasks_and_says_how_many_of_all() {
        let document = fixture::document();
        let filtered = State {
            filter: "test".to_owned(),
            typing: true,
            ..State::new()
        };
        let drawn = screen(&document, &filtered);
        assert!(drawn.contains("tasks /test (1 of 2)"), "{drawn}");
        assert!(drawn.contains("> hub/api:test"), "{drawn}");
        assert!(!drawn.contains("hub/api:build "), "{drawn}");
        assert!(drawn.contains("type to filter"), "{drawn}");
        let nothing = State {
            filter: "zzz".to_owned(),
            ..State::new()
        };
        assert!(screen(&document, &nothing).contains("no task matches the filter"));
    }

    #[test]
    fn fitted_keeps_the_end_of_an_address() {
        assert_eq!(fitted("hub/api:build", 20), "hub/api:build");
        assert_eq!(fitted("hub/api:build", 8), "…i:build");
        assert_eq!(fitted("hub/api:build", 0), "");
    }

    #[test]
    fn the_view_says_it_is_reading_the_tasks_until_they_arrive() {
        let document = Document::new(Vec::new());
        let reading = State {
            reading: true,
            ..State::new()
        };
        let drawn = screen(&document, &reading);
        assert!(drawn.contains("reading the tasks"), "{drawn}");
        assert!(drawn.contains("reading the states of the tasks"), "{drawn}");
        assert!(screen(&document, &State::new()).contains("no tasks here"));
    }

    #[test]
    fn a_short_release_status_takes_a_short_pane() {
        let mut document = fixture::document();
        document.set_release(ReleasePane::Unavailable {
            reason: "the root file names no environment".to_owned(),
        });
        let drawn = buffer_lines(&render(&document, &State::new()));
        let title = drawn
            .iter()
            .position(|line| line.contains("release status"))
            .unwrap();
        assert_eq!(
            title,
            24 - 1 - 3,
            "one line and its borders above the footer"
        );
    }

    #[test]
    fn viewport_stays_steady_while_moving_inside_the_visible_window() {
        assert_eq!(adjust_viewport(0, 9, 5, 10), 5);
        assert_eq!(adjust_viewport(5, 7, 5, 10), 5);
        assert_eq!(adjust_viewport(5, 4, 5, 10), 4);
    }

    #[test]
    fn the_selected_task_is_marked_and_bold_whatever_the_colours() {
        let document = fixture::document();
        let buffer = render(&document, &State::new());
        let width = usize::from(buffer.area.width);
        let drawn = buffer_lines(&buffer);
        let index = drawn
            .iter()
            .position(|line| line.contains("> hub/api:build"))
            .unwrap();
        let column = drawn[index].find('>').unwrap();
        let cell = &buffer.content()[index * width + column];
        assert!(cell.modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn the_output_pane_shows_the_output_of_the_selected_task_and_follows_the_selection() {
        let mut document = fixture::document();
        document.tasks[0].output = vec!["compiled core".to_owned()];
        document.tasks[1].output = vec!["running 3 tests".to_owned(), "test result: ok".to_owned()];
        let first = screen(&document, &State::new());
        assert!(first.contains("output: hub/api:build"));
        assert!(first.contains("compiled core"));
        assert!(!first.contains("running 3 tests"));
        let second = screen(
            &document,
            &State {
                selected: 1,
                ..State::new()
            },
        );
        assert!(second.contains("output: hub/api:test"));
        assert!(second.contains("test result: ok"));
        assert!(!second.contains("compiled core"));
    }

    #[test]
    fn the_output_pane_ends_at_the_last_line_until_it_is_scrolled_back() {
        let mut document = fixture::document();
        document.tasks[0].output = (1..=40).map(|line| format!("line {line:02}")).collect();
        let following = screen(&document, &State::new());
        assert!(following.contains("line 40"));
        assert!(!following.contains("line 01"));
        let scrolled = screen(
            &document,
            &State {
                output_back: 30,
                ..State::new()
            },
        );
        assert!(scrolled.contains("line 10"));
        assert!(!scrolled.contains("line 40"));
    }

    #[test]
    fn a_task_with_no_output_says_so() {
        let drawn = screen(&fixture::document(), &State::new());
        assert!(drawn.contains("no output yet"));
    }

    #[test]
    fn the_release_pane_shows_every_row_of_the_release_status() {
        let drawn = screen(&fixture::document(), &State::new());
        assert!(row_with(&drawn, "hub/api  ").contains("prod"));
        assert!(row_with(&drawn, "hub/api  ").contains("7c1e0d4a9b1f"));
        assert!(row_with(&drawn, "hub/api  ").contains("window"));
        assert!(row_with(&drawn, "portal").contains("dev"));
    }

    #[test]
    fn without_a_token_the_release_pane_says_what_is_missing_and_the_others_still_draw() {
        let mut document = fixture::document();
        document.set_release(ReleasePane::Unavailable {
            reason: "github: no token: set GITHUB_TOKEN or GH_TOKEN".to_owned(),
        });
        let drawn = screen(&document, &State::new());
        assert!(
            drawn.contains("release status is not available: github: no token: set GITHUB_TOKEN")
        );
        assert!(drawn.contains("> hub/api:build"));
    }

    #[test]
    fn the_release_pane_says_it_is_loading_before_github_answers() {
        let mut document = fixture::document();
        document.set_release(ReleasePane::Loading);
        assert!(screen(&document, &State::new()).contains("reading the release status"));
    }

    #[test]
    fn the_focused_pane_has_brackets_around_its_title() {
        let document = fixture::document();
        for (pane, title) in [
            (Pane::Tasks, "tasks"),
            (Pane::Output, "output"),
            (Pane::Release, "release status"),
        ] {
            let drawn = screen(
                &document,
                &State {
                    pane,
                    ..State::new()
                },
            );
            assert!(drawn.contains(&format!("[{title}")), "{title}");
        }
        let drawn = screen(&document, &State::new());
        assert!(!drawn.contains("[release status]"));
    }

    #[test]
    fn the_panes_have_plain_borders() {
        let drawn = screen(&fixture::document(), &State::new());
        assert!(drawn.contains('\u{250c}') && drawn.contains('\u{2518}'));
        assert!(!drawn.contains('\u{256d}'));
    }

    #[test]
    fn the_footer_lists_the_keys_and_the_task_that_needs_a_confirmation() {
        let mut document = fixture::document();
        assert_eq!(
            footer(&document, &State::new()),
            "up/down select  enter run  a run stale  / filter  tab pane  q quit"
        );
        document.tasks.push(fixture::confirming("hub/api:deploy"));
        let footer_text = footer(
            &document,
            &State {
                selected: 2,
                ..State::new()
            },
        );
        assert!(
            footer_text
                .starts_with("this task needs a confirmation: run it with urepo task run | ")
        );
        let last = buffer_lines(&render(
            &document,
            &State {
                selected: 2,
                ..State::new()
            },
        ))
        .pop()
        .unwrap();
        assert!(last.starts_with("this task needs a confirmation"));
    }

    #[test]
    fn the_footer_says_a_run_is_going_on_and_how_the_last_one_ended() {
        let mut document = fixture::document();
        document.begin_run();
        assert!(footer(&document, &State::new()).starts_with("running | "));
        document.end_run(Err("a tool is not installed".to_owned()));
        assert!(footer(&document, &State::new()).starts_with("a tool is not installed | "));
    }

    #[test]
    fn scroll_offsets_clamp_when_content_shrinks() {
        assert_eq!(adjust_viewport(10, 2, 5, 4), 0);
        assert_eq!(adjust_viewport(10, 6, 4, 8), 4);
        let mut document = fixture::document();
        document.set_release(ReleasePane::Loading);
        let drawn = screen(
            &document,
            &State {
                release_down: 50,
                ..State::new()
            },
        );
        assert!(drawn.contains("reading the release status"));
    }
}
