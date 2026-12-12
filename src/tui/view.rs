//! Drawing the interface, laid out as in the design sketch.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::daemon::Link;
use crate::mixer::ToyView;
use crate::tui::app::App;

/// Draws the toy list, the keys and the upstream link.
pub fn draw(frame: &mut Frame, app: &App, toys: &[ToyView], link: &Link, notice: Option<&str>) {
    let [body, footer] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(3)]).areas(frame.area());
    let mut lines = vec![Line::from(format!(" {:<21}{:<16}OUTPUT", "TOY", "MODE"))];
    for (i, toy) in toys.iter().enumerate() {
        let (marker, mode) = if i == app.selected {
            ("▸", format!("◂ {} ▸", toy.mode.label()))
        } else {
            (" ", format!("  {}", toy.mode.label()))
        };
        lines.push(Line::from(format!("{marker}{:<21.20}{mode}", toy.name)));
    }
    if toys.is_empty() {
        lines.push(Line::from(" No toys yet: waiting for the real server."));
    }
    frame.render_widget(Paragraph::new(lines), body);
    let mut bottom = vec![
        Line::from(" ↑↓ toy   ←→ mode   q quit"),
        Line::from(format!(" upstream: {link}")),
    ];
    bottom.extend(notice.map(|n| Line::from(format!(" {n}"))));
    frame.render_widget(Paragraph::new(bottom), footer);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mixer::{Mode, OutputClass};
    use crate::tui::app::tests::toy;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    pub(crate) fn screen(app: &App, toys: &[ToyView], link: &Link, notice: Option<&str>) -> String {
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        terminal
            .draw(|frame| draw(frame, app, toys, link, notice))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text = text.trim_end().to_owned();
            text.push('\n');
        }
        text
    }

    fn toys() -> Vec<ToyView> {
        vec![
            toy(7, "Edge", Mode::Strongest, &Mode::ALL),
            toy(9, "Stroker", Mode::Latest, OutputClass::Position.modes()),
        ]
    }

    #[test]
    fn lists_toys_with_modes_and_marks_the_selection() {
        let app = App {
            selected: 1,
            ..App::default()
        };
        let text = screen(&app, &toys(), &Link::Connected("Intiface".into()), None);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], " TOY                  MODE            OUTPUT");
        assert_eq!(lines[1], " Edge                   strongest");
        assert_eq!(lines[2], "▸Stroker              ◂ latest ▸");
    }

    #[test]
    fn footer_shows_keys_and_link() {
        let text = screen(&App::default(), &toys(), &Link::Connecting, None);
        assert!(text.contains(" ↑↓ toy   ←→ mode   q quit"), "{text}");
        assert!(text.contains(" upstream: connecting"), "{text}");
        let text = screen(
            &App::default(),
            &toys(),
            &Link::Down("refused".into()),
            None,
        );
        assert!(text.contains(" upstream: down (refused)"), "{text}");
        let text = screen(&App::default(), &toys(), &Link::Connected("X".into()), None);
        assert!(text.contains(" upstream: connected to X"), "{text}");
    }

    #[test]
    fn a_notice_is_shown() {
        let text = screen(
            &App::default(),
            &toys(),
            &Link::Connecting,
            Some("cannot write"),
        );
        assert!(text.contains(" cannot write"), "{text}");
    }

    #[test]
    fn no_toys_says_waiting() {
        let text = screen(&App::default(), &[], &Link::Connecting, None);
        assert!(
            text.contains(" No toys yet: waiting for the real server."),
            "{text}"
        );
    }
}
