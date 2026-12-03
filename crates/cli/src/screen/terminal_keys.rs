//! The keyboard, as a stream of the keys the view acts on.

use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures::future;
use futures::stream::{Stream, StreamExt as _};

use crate::screen::keys::Key;

/// The keys pressed on the terminal, as they arrive. The stream waits
/// without blocking whatever else is polled with it, and ends when the
/// terminal's input ends.
#[expect(
    clippy::disallowed_methods,
    reason = "the command draws the full screen itself, the one exception to the seam"
)]
pub(crate) fn stream() -> impl Stream<Item = Key> + Unpin {
    EventStream::new().filter_map(|event| future::ready(event.ok().and_then(key_of)))
}

/// The key an event means, when it is one the view acts on: a press, not a
/// release or a repeat.
fn key_of(event: Event) -> Option<Key> {
    let Event::Key(KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        ..
    }) = event
    else {
        return None;
    };
    match code {
        KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => Some(Key::Interrupt),
        KeyCode::Char(character) if !modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Key::Char(character))
        }
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Tab => Some(Key::Tab),
        KeyCode::Esc => Some(Key::Escape),
        KeyCode::Backspace => Some(Key::Backspace),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyEventState;

    use super::*;

    fn event(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Event {
        Event::Key(KeyEvent {
            code,
            modifiers,
            kind,
            state: KeyEventState::NONE,
        })
    }

    fn press(code: KeyCode) -> Event {
        event(code, KeyModifiers::NONE, KeyEventKind::Press)
    }

    #[test]
    fn the_keys_of_the_view_are_read_from_presses() {
        assert_eq!(key_of(press(KeyCode::Up)), Some(Key::Up));
        assert_eq!(key_of(press(KeyCode::Enter)), Some(Key::Enter));
        assert_eq!(key_of(press(KeyCode::Tab)), Some(Key::Tab));
        assert_eq!(key_of(press(KeyCode::Esc)), Some(Key::Escape));
        assert_eq!(key_of(press(KeyCode::Backspace)), Some(Key::Backspace));
        assert_eq!(key_of(press(KeyCode::Char('j'))), Some(Key::Char('j')));
        assert_eq!(key_of(press(KeyCode::F(1))), None);
    }

    #[test]
    fn control_c_interrupts_and_other_control_keys_do_nothing() {
        let control = |character| {
            event(
                KeyCode::Char(character),
                KeyModifiers::CONTROL,
                KeyEventKind::Press,
            )
        };
        assert_eq!(key_of(control('c')), Some(Key::Interrupt));
        assert_eq!(key_of(control('q')), None);
    }

    #[test]
    fn a_release_is_not_a_key() {
        let released = event(
            KeyCode::Char('q'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert_eq!(key_of(released), None);
        assert_eq!(key_of(Event::Resize(80, 24)), None);
    }
}
