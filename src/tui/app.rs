//! The interface's own state and what each key does.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::daemon::Control;
use crate::mixer::ToyView;

/// Which toy is selected, and whether to quit.
#[derive(Debug, Default)]
pub struct App {
    pub selected: usize,
    pub quit: bool,
}

impl App {
    /// Keeps the selection inside a list of `toys` toys.
    pub fn clamp(&mut self, toys: usize) {
        self.selected = self.selected.min(toys.saturating_sub(1));
    }

    /// Handles one key: `↑↓` select a toy, `←→` ask for the selected toy's
    /// previous or next mode, `q`, Esc or Ctrl-C quit.
    pub fn on_key(&mut self, key: KeyEvent, toys: &[ToyView]) -> Option<Control> {
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            _ if ctrl_c => self.quit = true,
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => {
                self.selected += 1;
                self.clamp(toys.len());
            }
            KeyCode::Left | KeyCode::Right => {
                let toy = toys.get(self.selected)?;
                let mode = if key.code == KeyCode::Left {
                    toy.mode.prev(toy.modes)
                } else {
                    toy.mode.next(toy.modes)
                };
                return Some(Control::SetMode(toy.index, mode));
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mixer::{Mode, OutputClass, ToyView};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    pub(crate) fn toy(index: u32, name: &str, mode: Mode, modes: &'static [Mode]) -> ToyView {
        ToyView {
            index,
            name: name.into(),
            mode,
            modes,
            output: 0.0,
            programs: vec![],
        }
    }

    fn toys() -> Vec<ToyView> {
        vec![
            toy(7, "Edge", Mode::Strongest, &Mode::ALL),
            toy(9, "Stroker", Mode::Latest, OutputClass::Position.modes()),
        ]
    }

    pub(crate) fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn arrows_move_and_clamp() {
        let mut app = App::default();
        let toys = toys();
        assert_eq!(app.on_key(key(KeyCode::Up), &toys), None);
        assert_eq!(app.selected, 0);
        app.on_key(key(KeyCode::Down), &toys);
        assert_eq!(app.selected, 1);
        app.on_key(key(KeyCode::Down), &toys);
        assert_eq!(app.selected, 1);
        app.on_key(key(KeyCode::Up), &toys);
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn right_sends_the_next_allowed_mode() {
        let mut app = App::default();
        assert_eq!(
            app.on_key(key(KeyCode::Right), &toys()),
            Some(Control::SetMode(7, Mode::Latest))
        );
        assert_eq!(
            app.on_key(key(KeyCode::Left), &toys()),
            Some(Control::SetMode(7, Mode::Add))
        );
    }

    #[test]
    fn left_on_a_position_toy_cycles_two_modes() {
        let mut app = App {
            selected: 1,
            ..App::default()
        };
        assert_eq!(
            app.on_key(key(KeyCode::Left), &toys()),
            Some(Control::SetMode(9, Mode::Priority))
        );
        assert_eq!(
            app.on_key(key(KeyCode::Right), &toys()),
            Some(Control::SetMode(9, Mode::Priority))
        );
    }

    #[test]
    fn mode_keys_with_no_toys_do_nothing() {
        let mut app = App::default();
        assert_eq!(app.on_key(key(KeyCode::Right), &[]), None);
        assert_eq!(app.on_key(key(KeyCode::Down), &[]), None);
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn q_esc_and_ctrl_c_quit() {
        for k in [
            key(KeyCode::Char('q')),
            key(KeyCode::Esc),
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ] {
            let mut app = App::default();
            assert_eq!(app.on_key(k, &toys()), None);
            assert!(app.quit, "{k:?}");
        }
        let mut app = App::default();
        app.on_key(key(KeyCode::Char('c')), &toys());
        assert!(!app.quit);
    }

    #[test]
    fn selection_follows_a_shrinking_list() {
        let mut app = App {
            selected: 1,
            ..App::default()
        };
        app.clamp(1);
        assert_eq!(app.selected, 0);
        app.clamp(0);
        assert_eq!(app.selected, 0);
    }
}
