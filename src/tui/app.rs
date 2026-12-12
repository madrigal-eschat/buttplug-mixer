//! The interface's own state and what each key does.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::daemon::Control;
use crate::mixer::ToyView;

/// Which list the arrow keys move in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Toys,
    Programs,
}

/// The selected toy and program, the focus, and whether to quit.
#[derive(Debug, Default)]
pub struct App {
    pub selected: usize,
    pub focus: Focus,
    /// The selected program, by name, so it stays selected as it moves.
    pub program: Option<String>,
    pub quit: bool,
}

impl App {
    /// Keeps the toy selection inside a list of `toys` toys.
    pub fn clamp(&mut self, toys: usize) {
        self.selected = self.selected.min(toys.saturating_sub(1));
    }

    /// Returns to the toys when the selected toy has no programs.
    pub fn clamp_programs(&mut self, programs: usize) {
        if programs == 0 {
            self.focus = Focus::Toys;
        }
    }

    /// Where the selected program is in `programs`; the first if it is not
    /// there.
    pub fn program(&self, programs: &[&str]) -> usize {
        programs
            .iter()
            .position(|p| Some(*p) == self.program.as_deref())
            .unwrap_or(0)
    }

    /// Handles one key. `programs` are the selected toy's programs, in
    /// order. On the toys `↑↓` select a toy and `←→` ask for its previous or
    /// next mode; on the programs `↑↓` select a program and `+`/`-` move it
    /// up or down the priority order. Tab switches between them; `q`, Esc or
    /// Ctrl-C quit.
    pub fn on_key(
        &mut self,
        key: KeyEvent,
        toys: &[ToyView],
        programs: &[&str],
    ) -> Option<Control> {
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        match (self.focus, key.code) {
            (_, KeyCode::Char('q') | KeyCode::Esc) => self.quit = true,
            _ if ctrl_c => self.quit = true,
            (Focus::Toys, KeyCode::Tab) if !programs.is_empty() => self.focus = Focus::Programs,
            (Focus::Programs, KeyCode::Tab) => self.focus = Focus::Toys,
            (Focus::Toys, KeyCode::Up) => self.selected = self.selected.saturating_sub(1),
            (Focus::Toys, KeyCode::Down) => {
                self.selected += 1;
                self.clamp(toys.len());
            }
            (Focus::Toys, KeyCode::Left | KeyCode::Right) => {
                let toy = toys.get(self.selected)?;
                let mode = if key.code == KeyCode::Left {
                    toy.mode.prev(toy.modes)
                } else {
                    toy.mode.next(toy.modes)
                };
                return Some(Control::SetMode(toy.index, mode));
            }
            (Focus::Programs, KeyCode::Up | KeyCode::Down) => {
                let at = self.program(programs);
                let to = if key.code == KeyCode::Up {
                    at.saturating_sub(1)
                } else {
                    (at + 1).min(programs.len() - 1)
                };
                self.program = Some(programs[to].to_owned());
            }
            (Focus::Programs, KeyCode::Char(c @ ('+' | '-'))) => {
                let name = programs[self.program(programs)].to_owned();
                self.program = Some(name.clone());
                return Some(Control::MovePriority { name, up: c == '+' });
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
        assert_eq!(app.on_key(key(KeyCode::Up), &toys, &[]), None);
        assert_eq!(app.selected, 0);
        app.on_key(key(KeyCode::Down), &toys, &[]);
        assert_eq!(app.selected, 1);
        app.on_key(key(KeyCode::Down), &toys, &[]);
        assert_eq!(app.selected, 1);
        app.on_key(key(KeyCode::Up), &toys, &[]);
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn right_sends_the_next_allowed_mode() {
        let mut app = App::default();
        assert_eq!(
            app.on_key(key(KeyCode::Right), &toys(), &[]),
            Some(Control::SetMode(7, Mode::Latest))
        );
        assert_eq!(
            app.on_key(key(KeyCode::Left), &toys(), &[]),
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
            app.on_key(key(KeyCode::Left), &toys(), &[]),
            Some(Control::SetMode(9, Mode::Priority))
        );
        assert_eq!(
            app.on_key(key(KeyCode::Right), &toys(), &[]),
            Some(Control::SetMode(9, Mode::Priority))
        );
    }

    #[test]
    fn mode_keys_with_no_toys_do_nothing() {
        let mut app = App::default();
        assert_eq!(app.on_key(key(KeyCode::Right), &[], &[]), None);
        assert_eq!(app.on_key(key(KeyCode::Down), &[], &[]), None);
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
            assert_eq!(app.on_key(k, &toys(), &[]), None);
            assert!(app.quit, "{k:?}");
        }
        let mut app = App::default();
        app.on_key(key(KeyCode::Char('c')), &toys(), &[]);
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

    const PROGRAMS: [&str; 3] = ["a", "b", "c"];

    fn on_programs() -> App {
        let mut app = App::default();
        assert_eq!(app.on_key(key(KeyCode::Tab), &toys(), &PROGRAMS), None);
        assert_eq!(app.focus, Focus::Programs);
        app
    }

    #[test]
    fn tab_switches_focus() {
        let mut app = on_programs();
        app.on_key(key(KeyCode::Tab), &toys(), &PROGRAMS);
        assert_eq!(app.focus, Focus::Toys);
    }

    #[test]
    fn tab_with_no_programs_stays_on_the_toys() {
        let mut app = App::default();
        app.on_key(key(KeyCode::Tab), &toys(), &[]);
        assert_eq!(app.focus, Focus::Toys);
    }

    #[test]
    fn arrows_on_programs_select_a_program() {
        let mut app = on_programs();
        assert_eq!(app.program(&PROGRAMS), 0);
        app.on_key(key(KeyCode::Up), &toys(), &PROGRAMS);
        assert_eq!(app.program(&PROGRAMS), 0);
        for _ in 0..3 {
            app.on_key(key(KeyCode::Down), &toys(), &PROGRAMS);
        }
        assert_eq!(app.program(&PROGRAMS), 2);
        app.on_key(key(KeyCode::Up), &toys(), &PROGRAMS);
        assert_eq!(app.program(&PROGRAMS), 1);
        assert_eq!(app.selected, 0);
        assert_eq!(app.on_key(key(KeyCode::Right), &toys(), &PROGRAMS), None);
    }

    #[test]
    fn the_selected_program_is_kept_by_name() {
        let mut app = on_programs();
        app.on_key(key(KeyCode::Down), &toys(), &PROGRAMS);
        assert_eq!(app.program(&["b", "a"]), 0);
        assert_eq!(app.program(&["c"]), 0);
    }

    #[test]
    fn plus_raises_the_selected_program() {
        let mut app = on_programs();
        app.on_key(key(KeyCode::Down), &toys(), &PROGRAMS);
        assert_eq!(
            app.on_key(key(KeyCode::Char('+')), &toys(), &PROGRAMS),
            Some(Control::MovePriority {
                name: "b".into(),
                up: true
            })
        );
        assert_eq!(app.program(&["b", "a", "c"]), 0);
    }

    #[test]
    fn minus_lowers_it() {
        let mut app = on_programs();
        assert_eq!(
            app.on_key(key(KeyCode::Char('-')), &toys(), &PROGRAMS),
            Some(Control::MovePriority {
                name: "a".into(),
                up: false
            })
        );
    }

    #[test]
    fn priority_keys_on_the_toys_do_nothing() {
        let mut app = App::default();
        assert_eq!(
            app.on_key(key(KeyCode::Char('+')), &toys(), &PROGRAMS),
            None
        );
    }

    #[test]
    fn focus_returns_to_the_toys_when_the_programs_go() {
        let mut app = on_programs();
        app.clamp_programs(2);
        assert_eq!(app.focus, Focus::Programs);
        app.clamp_programs(0);
        assert_eq!(app.focus, Focus::Toys);
    }
}
