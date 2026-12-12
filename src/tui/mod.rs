//! The terminal interface: the toy list and mode selection from the design
//! sketch, drawn with ratatui and driven by crossterm key events.

pub mod activity;
pub mod app;
pub mod view;

use std::io;
use std::time::Duration;

use crossterm::event::Event;
use futures::{Stream, StreamExt};
use ratatui::Terminal;
use ratatui::backend::Backend;

use crate::daemon::Handle;
use activity::Activity;
use app::App;

/// How often the graphs take a sample and the screen redraws.
const TICK: Duration = Duration::from_millis(250);

/// Runs the interface on `terminal` until the user quits or `keys` ends,
/// redrawing on every key and every tick.
pub async fn run<B: Backend>(
    terminal: &mut Terminal<B>,
    handle: &Handle,
    keys: impl Stream<Item = io::Result<Event>>,
) -> io::Result<()>
where
    B::Error: Send + Sync + 'static,
{
    let mut keys = std::pin::pin!(keys);
    let mut app = App::default();
    let mut activity = Activity::new(view::GRAPH);
    let mut tick = tokio::time::interval(TICK);
    while !app.quit {
        let (toys, priority) = {
            let state = handle.state.lock().expect("state lock");
            (state.mixer.snapshot(), state.mixer.effective_priority())
        };
        app.clamp(toys.len());
        let incoming = toys
            .get(app.selected)
            .map(|toy| activity.incoming(toy.index, &priority))
            .unwrap_or_default();
        let names: Vec<&str> = incoming.iter().map(|p| p.name).collect();
        app.clamp_programs(names.len());
        let link = handle.link.borrow().clone();
        let notice = handle.notice.borrow().clone();
        let screen = view::Screen {
            app: &app,
            toys: &toys,
            activity: &activity,
            incoming: &incoming,
            link: &link,
            notice: notice.as_deref(),
        };
        terminal
            .draw(|frame| view::draw(frame, &screen))
            .map_err(io::Error::other)?;
        let event = tokio::select! {
            biased;
            event = keys.next() => event,
            _ = tick.tick() => {
                activity.sample(&toys);
                continue;
            }
        };
        match event {
            Some(Ok(Event::Key(key))) => {
                if let Some(control) = app.on_key(key, &toys, &names) {
                    let _ = handle.control.send(control).await;
                }
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e),
            None => break,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::daemon::tests::{connected, settings};
    use crate::downstream::tests::{edge, start as start_fake};
    use crate::mixer::Mode;
    use crate::tui::app::tests::key;
    use crossterm::event::{KeyCode, KeyEvent};
    use ratatui::backend::TestBackend;

    fn keys(codes: &[KeyCode]) -> Vec<io::Result<Event>> {
        codes.iter().map(|c| Ok(Event::Key(key(*c)))).collect()
    }

    async fn daemon() -> (crate::downstream::tests::Fake, Handle) {
        let fake = start_fake(&[edge(7)]).await;
        let mut handle = crate::daemon::start(settings(fake.addr, None), Config::default())
            .await
            .unwrap();
        connected(&mut handle).await;
        (fake, handle)
    }

    #[tokio::test]
    async fn right_then_q_changes_the_mode_and_quits() {
        let (_fake, handle) = daemon().await;
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        let events = futures::stream::iter(keys(&[KeyCode::Right, KeyCode::Char('q')]));
        run(&mut terminal, &handle, events).await.unwrap();
        let state = handle.state.clone();
        // Shutting down lets the mixing loop finish the control it was sent.
        handle.shutdown().await;
        assert_eq!(state.lock().unwrap().mixer.mode(7), Some(Mode::Latest));
        let screen = format!("{:?}", terminal.backend().buffer());
        assert!(screen.contains("Edge"), "{screen}");
    }

    #[tokio::test]
    async fn minus_on_a_program_lowers_it_in_the_priority_order() {
        use crate::daemon::tests::{running, toy_value};
        use crate::downstream::tests::{V3, v4_client, vibrate};
        let (mut fake, handle) = running(Config::default(), None).await;
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 0, 0.6).await;
        toy_value(&mut fake).await;
        let mut three = V3::connect(handle.listen, "three").await;
        let devices = three.devices().await;
        three.scalar(&devices[0], 0, 0.3).await;
        let before = handle.state.lock().unwrap().mixer.effective_priority();
        assert_eq!(before, ["four", "three"]);
        let mut terminal = Terminal::new(TestBackend::new(60, 14)).unwrap();
        // Pause before each key, so the graphs take samples first.
        let codes = [KeyCode::Tab, KeyCode::Char('-'), KeyCode::Char('q')];
        let events = futures::stream::iter(keys(&codes)).then(|event| async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            event
        });
        run(&mut terminal, &handle, events).await.unwrap();
        let state = handle.state.clone();
        handle.shutdown().await;
        let after = state.lock().unwrap().mixer.effective_priority();
        assert_eq!(after, ["three", "four"]);
        let screen = format!("{:?}", terminal.backend().buffer());
        assert!(screen.contains("Edge, incoming"), "{screen}");
        drop(three);
    }

    #[tokio::test]
    async fn other_events_redraw_and_the_end_of_input_stops() {
        let (_fake, handle) = daemon().await;
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        let events = futures::stream::iter(vec![Ok(Event::Resize(60, 12)), Ok(Event::FocusLost)]);
        run(&mut terminal, &handle, events).await.unwrap();
    }

    #[tokio::test]
    async fn a_broken_terminal_is_an_error() {
        let (_fake, handle) = daemon().await;
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        let events = futures::stream::iter(vec![Err(io::Error::other("gone"))]);
        let err = run(&mut terminal, &handle, events).await.unwrap_err();
        assert_eq!(err.to_string(), "gone");
    }

    #[tokio::test]
    async fn it_redraws_while_waiting_for_keys() {
        let (_fake, handle) = daemon().await;
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        let later = futures::stream::once(async {
            tokio::time::sleep(Duration::from_millis(350)).await;
            Ok(Event::Key(KeyEvent::from(KeyCode::Char('q'))))
        });
        run(&mut terminal, &handle, Box::pin(later)).await.unwrap();
    }
}
