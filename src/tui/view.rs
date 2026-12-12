//! Drawing the interface, laid out as in the design sketch.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::daemon::Link;
use crate::mixer::ToyView;
use crate::tui::activity::{Activity, Incoming, sparkline};
use crate::tui::app::{App, Focus};

/// The width of an activity graph, in samples.
pub const GRAPH: usize = 8;

/// Everything one frame shows.
pub struct Screen<'a> {
    pub app: &'a App,
    pub toys: &'a [ToyView],
    pub activity: &'a Activity,
    /// The selected toy's programs, in the priority order.
    pub incoming: &'a [Incoming<'a>],
    pub link: &'a Link,
    pub notice: Option<&'a str>,
}

/// Draws the toy list with graphs, the selected toy's programs, the keys
/// and the upstream link.
pub fn draw(frame: &mut Frame, screen: &Screen) {
    let app = screen.app;
    let [body, footer] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(3)]).areas(frame.area());
    let mut lines = vec![Line::from(format!(" {:<21}{:<16}OUTPUT", "TOY", "MODE"))];
    for (i, toy) in screen.toys.iter().enumerate() {
        let selected = i == app.selected;
        let marker = if selected { "▸" } else { " " };
        let mode = if selected && app.focus == Focus::Toys {
            format!("◂ {} ▸", toy.mode.label())
        } else {
            format!("  {}", toy.mode.label())
        };
        let graph = sparkline(screen.activity.output(toy.index));
        lines.push(Line::from(format!(
            "{marker}{:<21.20}{mode:<16}{graph}",
            toy.name
        )));
    }
    match screen.toys.get(app.selected) {
        None => lines.push(Line::from(" No toys yet: waiting for the real server.")),
        Some(toy) => {
            lines.push(Line::from(""));
            lines.push(Line::from(format!(" {}, incoming", toy.name)));
            let names: Vec<&str> = screen.incoming.iter().map(|p| p.name).collect();
            let chosen = app.program(&names);
            for (i, program) in screen.incoming.iter().enumerate() {
                let focused = app.focus == Focus::Programs && i == chosen;
                let marker = if focused { "▸" } else { " " };
                let graph = sparkline(program.history);
                let percent = (program.level() * 100.0).round();
                lines.push(Line::from(format!(
                    " {marker}{:<21.20}{graph:<GRAPH$}{percent:>9}%",
                    program.name
                )));
            }
            if screen.incoming.is_empty() {
                lines.push(Line::from("  no program is using it"));
            }
        }
    }
    frame.render_widget(Paragraph::new(lines), body);
    let keys = match app.focus {
        Focus::Toys => " ↑↓ toy   ←→ mode   tab programs   q quit",
        Focus::Programs => " ↑↓ program   +- priority   tab toys   q quit",
    };
    let mut bottom = vec![
        Line::from(keys),
        Line::from(format!(" upstream: {}", screen.link)),
    ];
    bottom.extend(screen.notice.map(|n| Line::from(format!(" {n}"))));
    frame.render_widget(Paragraph::new(bottom), footer);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mixer::{Mode, OutputClass, ProgramLevel};
    use crate::tui::activity::Activity;
    use crate::tui::app::Focus;
    use crate::tui::app::tests::toy;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    pub(crate) fn render(screen: &Screen) -> String {
        let mut terminal = Terminal::new(TestBackend::new(60, 14)).unwrap();
        terminal.draw(|frame| draw(frame, screen)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            let mut line = String::new();
            for x in 0..buffer.area.width {
                line.push_str(buffer[(x, y)].symbol());
            }
            text.push_str(line.trim_end());
            text.push('\n');
        }
        text
    }

    fn toys() -> Vec<ToyView> {
        let mut edge = toy(7, "Edge", Mode::Strongest, &Mode::ALL);
        edge.output = 0.7;
        edge.programs = vec![
            ProgramLevel {
                client: 1,
                name: "haptics-bridge".into(),
                level: 0.7,
            },
            ProgramLevel {
                client: 2,
                name: "scriptplayer".into(),
                level: 0.35,
            },
        ];
        vec![
            edge,
            toy(9, "Stroker", Mode::Latest, OutputClass::Position.modes()),
        ]
    }

    /// Draws `toys` after two samples, with no priority order.
    fn screen_of(app: &App, toys: &[ToyView], link: &Link, notice: Option<&str>) -> String {
        let mut activity = Activity::new(8);
        let mut quiet = toys.to_vec();
        quiet.iter_mut().for_each(|t| t.output = 0.0);
        activity.sample(&quiet);
        activity.sample(toys);
        let incoming = toys
            .get(app.selected)
            .map(|t| activity.incoming(t.index, &[]))
            .unwrap_or_default();
        render(&Screen {
            app,
            toys,
            activity: &activity,
            incoming: &incoming,
            link,
            notice,
        })
    }

    fn lines(text: &str) -> Vec<&str> {
        text.lines().collect()
    }

    #[test]
    fn lists_toys_with_modes_and_marks_the_selection() {
        let app = App {
            selected: 1,
            ..App::default()
        };
        let text = screen_of(&app, &toys(), &Link::Connected("Intiface".into()), None);
        let lines = lines(&text);
        assert_eq!(lines[0], " TOY                  MODE            OUTPUT");
        assert_eq!(lines[1], " Edge                   strongest     ▁▆");
        assert_eq!(lines[2], "▸Stroker              ◂ latest ▸      ▁▁");
    }

    #[test]
    fn output_column_shows_the_graph() {
        let text = screen_of(&App::default(), &toys(), &Link::Connecting, None);
        assert_eq!(lines(&text)[1], "▸Edge                 ◂ strongest ▸   ▁▆");
    }

    #[test]
    fn incoming_lists_programs_with_graph_and_percent() {
        let text = screen_of(&App::default(), &toys(), &Link::Connecting, None);
        let lines = lines(&text);
        assert_eq!(lines[3], "");
        assert_eq!(lines[4], " Edge, incoming");
        assert_eq!(lines[5], "  haptics-bridge       ▆▆             70%");
        assert_eq!(lines[6], "  scriptplayer         ▃▃             35%");
    }

    #[test]
    fn a_toy_with_no_programs_says_so() {
        let app = App {
            selected: 1,
            ..App::default()
        };
        let text = screen_of(&app, &toys(), &Link::Connecting, None);
        assert_eq!(lines(&text)[4], " Stroker, incoming");
        assert_eq!(lines(&text)[5], "  no program is using it");
    }

    #[test]
    fn the_selected_program_is_marked_when_focused() {
        let app = App {
            focus: Focus::Programs,
            ..App::default()
        };
        let text = screen_of(&app, &toys(), &Link::Connecting, None);
        let lines = lines(&text);
        assert_eq!(lines[1], "▸Edge                   strongest     ▁▆");
        assert!(lines[5].starts_with(" ▸haptics-bridge"), "{text}");
        assert!(lines[6].starts_with("  scriptplayer"), "{text}");
        assert!(
            text.contains(" ↑↓ program   +- priority   tab toys   q quit"),
            "{text}"
        );
    }

    #[test]
    fn footer_shows_keys_and_link() {
        let text = screen_of(&App::default(), &toys(), &Link::Connecting, None);
        assert!(
            text.contains(" ↑↓ toy   ←→ mode   tab programs   q quit"),
            "{text}"
        );
        assert!(text.contains(" upstream: connecting"), "{text}");
        let down = Link::Down("refused".into());
        let text = screen_of(&App::default(), &toys(), &down, None);
        assert!(text.contains(" upstream: down (refused)"), "{text}");
        let up = Link::Connected("X".into());
        let text = screen_of(&App::default(), &toys(), &up, None);
        assert!(text.contains(" upstream: connected to X"), "{text}");
    }

    #[test]
    fn a_notice_is_shown() {
        let text = screen_of(
            &App::default(),
            &toys(),
            &Link::Connecting,
            Some("cannot write"),
        );
        assert!(text.contains(" cannot write"), "{text}");
    }

    #[test]
    fn no_toys_says_waiting() {
        let text = screen_of(&App::default(), &[], &Link::Connecting, None);
        assert!(
            text.contains(" No toys yet: waiting for the real server."),
            "{text}"
        );
        assert!(!text.contains("incoming"), "{text}");
    }
}
