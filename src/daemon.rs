//! The mixer running: the listener for programs, the client of the real
//! server, and the loop that mixes one into the other.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};

use buttplug_server_device_config::DeviceConfigurationManager;

use crate::config::{self, Config};
use crate::downstream::{self, ProgramEvent};
use crate::mirror::build_mirror_config;
use crate::mixer::{Change, Mixer, Mode, ToyIndex};
use crate::upstream::{Upstream, UpstreamEvent};

/// How the mixer runs.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The real server's websocket address.
    pub upstream: String,
    /// Where programs connect.
    pub listen: SocketAddr,
    /// Where modes and the priority order are saved, if anywhere.
    pub config_path: Option<PathBuf>,
    /// How long to wait before connecting upstream again.
    pub retry: Duration,
    /// How long to scan upstream after connecting.
    pub scan_for: Duration,
}

/// The state of the connection to the real server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Connecting,
    /// Connected, with the server's name.
    Connected(String),
    /// Not connected, and why.
    Down(String),
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Link::Connecting => f.write_str("connecting"),
            Link::Connected(name) => write!(f, "connected to {name}"),
            Link::Down(why) => write!(f, "down ({why})"),
        }
    }
}

/// What the interface reads.
pub struct State {
    pub mixer: Mixer,
    pub config: Config,
}

/// What the interface asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    SetMode(ToyIndex, Mode),
    MovePriority { name: String, up: bool },
}

/// A running mixer. Dropping it stops the listener and the upstream
/// connection; `shutdown` also waits for the mixing loop.
pub struct Handle {
    pub state: Arc<Mutex<State>>,
    pub control: mpsc::Sender<Control>,
    pub link: watch::Receiver<Link>,
    /// The last problem worth telling the user, such as a failed save.
    pub notice: watch::Receiver<Option<String>>,
    /// The address programs connect to.
    pub listen: SocketAddr,
    tasks: JoinSet<()>,
    mixing: JoinHandle<()>,
}

impl Handle {
    /// Stops the listener and the upstream connection, then lets the mixing
    /// loop finish what it has.
    pub async fn shutdown(self) {
        let Handle {
            control,
            mut tasks,
            mixing,
            ..
        } = self;
        drop(control);
        tasks.shutdown().await;
        let _ = mixing.await;
    }
}

#[derive(Debug)]
pub enum DaemonError {
    Listen(SocketAddr, io::Error),
}

impl fmt::Display for DaemonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DaemonError::Listen(addr, e) => write!(f, "cannot listen on {addr}: {e}"),
        }
    }
}

type Current = watch::Receiver<Option<Arc<Upstream>>>;

/// Binds the listener and starts the listener, upstream and mixing tasks.
pub async fn start(settings: Settings, config: Config) -> Result<Handle, DaemonError> {
    let listener = TcpListener::bind(settings.listen)
        .await
        .map_err(|e| DaemonError::Listen(settings.listen, e))?;
    let listen = listener
        .local_addr()
        .expect("a bound listener has an address");
    let mut mixer = Mixer::new();
    mixer.set_priority(config.priority.clone());
    let state = Arc::new(Mutex::new(State { mixer, config }));
    let (mirrors_tx, mirrors) = watch::channel(Arc::new(build_mirror_config(&[])));
    let (programs_tx, programs) = mpsc::channel(256);
    let (control, controls) = mpsc::channel(16);
    let (link_tx, link) = watch::channel(Link::Connecting);
    let (notice_tx, notice) = watch::channel(None);
    let (current_tx, current) = watch::channel(None);
    let mut tasks = JoinSet::new();
    tasks.spawn(downstream::serve(listener, mirrors, programs_tx));
    tasks.spawn(run_upstream(
        settings.clone(),
        state.clone(),
        mirrors_tx,
        link_tx,
        current_tx,
    ));
    let mixing = tokio::spawn(run_mixing(
        settings,
        state.clone(),
        programs,
        controls,
        current,
        notice_tx,
    ));
    Ok(Handle {
        state,
        control,
        link,
        notice,
        listen,
        tasks,
        mixing,
    })
}

/// Connects upstream, keeps the mirrors and toys in step with it, and on a
/// drop resets every level and tries again (the design's proposal).
async fn run_upstream(
    settings: Settings,
    state: Arc<Mutex<State>>,
    mirrors: watch::Sender<Arc<DeviceConfigurationManager>>,
    link: watch::Sender<Link>,
    current: watch::Sender<Option<Arc<Upstream>>>,
) {
    loop {
        link.send_replace(Link::Connecting);
        match Upstream::connect(&settings.upstream, settings.scan_for).await {
            Ok(upstream) => {
                let upstream = Arc::new(upstream);
                let mut events = Box::pin(upstream.events());
                refresh(&upstream, &state, &mirrors);
                current.send_replace(Some(upstream.clone()));
                let name = upstream.server_name().unwrap_or_default();
                link.send_replace(Link::Connected(name));
                while let Some(UpstreamEvent::ToysChanged) = events.next().await {
                    refresh(&upstream, &state, &mirrors);
                }
                current.send_replace(None);
                link.send_replace(Link::Down("the server went away".into()));
            }
            Err(e) => {
                link.send_replace(Link::Down(e.to_string()));
            }
        }
        {
            let mut state = state.lock().expect("state lock");
            state.mixer.reset_levels();
            state.mixer.set_toys(vec![], |_| None);
        }
        mirrors.send_replace(Arc::new(build_mirror_config(&[])));
        tokio::time::sleep(settings.retry).await;
    }
}

/// Takes the upstream toys into the mixer, with remembered modes, and
/// rebuilds the mirrors for programs that connect from now on.
fn refresh(
    upstream: &Upstream,
    state: &Mutex<State>,
    mirrors: &watch::Sender<Arc<DeviceConfigurationManager>>,
) {
    let toys = upstream.toys();
    {
        let mut state = state.lock().expect("state lock");
        let State { mixer, config } = &mut *state;
        mixer.set_toys(toys.iter().map(|t| t.spec()).collect(), |name| {
            config.mode_for(name)
        });
    }
    mirrors.send_replace(Arc::new(build_mirror_config(&toys)));
}

/// Applies program events and controls to the mixer and sends the changes
/// upstream.
async fn run_mixing(
    settings: Settings,
    state: Arc<Mutex<State>>,
    mut programs: mpsc::Receiver<ProgramEvent>,
    mut controls: mpsc::Receiver<Control>,
    current: Current,
    notice: watch::Sender<Option<String>>,
) {
    loop {
        let changes = tokio::select! {
            Some(event) = programs.recv() => program_event(&state, event),
            Some(control) = controls.recv() => {
                let (changes, saved) = apply_control(&settings, &state, control);
                if let Err(e) = saved {
                    notice.send_replace(Some(e.to_string()));
                }
                changes
            }
            else => break,
        };
        send(&current, changes).await;
    }
}

fn program_event(state: &Mutex<State>, event: ProgramEvent) -> Vec<Change> {
    let mixer = &mut state.lock().expect("state lock").mixer;
    match event {
        ProgramEvent::Connected { client, name } => {
            mixer.connect(client, &name);
            vec![]
        }
        ProgramEvent::Output { client, key, value } => mixer.set_level(client, &key, value),
        ProgramEvent::Disconnected { client } => mixer.disconnect(client),
    }
}

/// Applies a control and remembers it in the config, saving it when there
/// is a file to save to.
fn apply_control(
    settings: &Settings,
    state: &Mutex<State>,
    control: Control,
) -> (Vec<Change>, Result<(), config::ConfigError>) {
    let mut state = state.lock().expect("state lock");
    let State { mixer, config } = &mut *state;
    let changes = match control {
        Control::SetMode(toy, mode) => {
            let changes = mixer.set_mode(toy, mode);
            let name = mixer
                .snapshot()
                .into_iter()
                .find(|t| t.index == toy)
                .map(|t| t.name);
            name.iter()
                .for_each(|name| config.remember_mode(name, mode));
            changes
        }
        Control::MovePriority { name, up } => {
            let changes = mixer.move_priority(&name, up);
            config.priority = mixer.priority().to_vec();
            changes
        }
    };
    let saved = settings
        .config_path
        .as_ref()
        .map_or(Ok(()), |path| config::save(path, config));
    (changes, saved)
}

/// Sends changes to the real server. With no server they are dropped; a
/// toy that went away between mixing and sending is dropped too.
async fn send(current: &Current, changes: Vec<Change>) {
    let upstream = current.borrow().clone();
    let Some(upstream) = upstream else {
        return;
    };
    for change in &changes {
        let _ = upstream.send(change).await;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::downstream::tests::{
        Fake, V3, edge, next_event, start as start_fake, start_on, v4_client, vibrate,
    };

    pub(crate) fn settings(upstream: SocketAddr, config_path: Option<PathBuf>) -> Settings {
        Settings {
            upstream: format!("ws://{upstream}"),
            listen: "127.0.0.1:0".parse().unwrap(),
            config_path,
            retry: Duration::from_millis(50),
            scan_for: Duration::from_millis(50),
        }
    }

    pub(crate) async fn connected(handle: &mut Handle) {
        let link = handle.link.wait_for(|l| matches!(l, Link::Connected(_)));
        tokio::time::timeout(Duration::from_secs(10), link)
            .await
            .expect("connected in time")
            .unwrap();
    }

    /// The next value the fake upstream's toy is set to.
    pub(crate) async fn toy_value(fake: &mut Fake) -> (u32, i32) {
        loop {
            if let ProgramEvent::Output { key, value, .. } = next_event(&mut fake.events).await {
                return (key.feature, value);
            }
        }
    }

    pub(crate) async fn running(config: Config, path: Option<PathBuf>) -> (Fake, Handle) {
        let fake = start_fake(&[edge(7)]).await;
        let mut handle = start(settings(fake.addr, path), config).await.unwrap();
        connected(&mut handle).await;
        (fake, handle)
    }

    #[tokio::test]
    async fn two_programs_mix_through_to_the_upstream_toy() {
        let (mut fake, handle) = running(Config::default(), None).await;
        assert_eq!(
            *handle.link.borrow(),
            Link::Connected("buttplug-mixer".into())
        );
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 0, 0.6).await;
        assert_eq!(toy_value(&mut fake).await, (0, 12));
        let mut three = V3::connect(handle.listen, "three").await;
        let devices = three.devices().await;
        three.scalar(&devices[0], 0, 0.3).await;
        vibrate(&four, 0, 0.0).await;
        assert_eq!(toy_value(&mut fake).await, (0, 6));
        let toys = handle.state.lock().unwrap().mixer.snapshot();
        assert_eq!(toys[0].programs.len(), 1);
    }

    #[tokio::test]
    async fn program_disconnect_drops_its_levels() {
        let (mut fake, handle) = running(Config::default(), None).await;
        let mut three = V3::connect(handle.listen, "three").await;
        let devices = three.devices().await;
        three.scalar(&devices[0], 1, 0.3).await;
        assert_eq!(toy_value(&mut fake).await, (1, 6));
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 1, 0.6).await;
        assert_eq!(toy_value(&mut fake).await, (1, 12));
        four.disconnect().await.unwrap();
        assert_eq!(toy_value(&mut fake).await, (1, 6));
    }

    #[tokio::test]
    async fn set_mode_remixes_and_is_saved_to_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let (mut fake, handle) = running(Config::default(), Some(path.clone())).await;
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 0, 0.6).await;
        assert_eq!(toy_value(&mut fake).await, (0, 12));
        let mut three = V3::connect(handle.listen, "three").await;
        let devices = three.devices().await;
        three.scalar(&devices[0], 0, 0.3).await;
        handle
            .control
            .send(Control::SetMode(7, Mode::Latest))
            .await
            .unwrap();
        assert_eq!(toy_value(&mut fake).await, (0, 6));
        assert_eq!(
            handle.state.lock().unwrap().mixer.mode(7),
            Some(Mode::Latest)
        );
        assert_eq!(
            config::load(&path).unwrap().mode_for("Edge"),
            Some(Mode::Latest)
        );
    }

    #[tokio::test]
    async fn remembered_modes_and_priority_apply_from_the_start() {
        let mut config = Config::default();
        config.remember_mode("Edge", Mode::Priority);
        config.priority = vec!["three".into()];
        let (mut fake, handle) = running(config, None).await;
        assert_eq!(
            handle.state.lock().unwrap().mixer.mode(7),
            Some(Mode::Priority)
        );
        let mut three = V3::connect(handle.listen, "three").await;
        let devices = three.devices().await;
        three.scalar(&devices[0], 0, 0.3).await;
        assert_eq!(toy_value(&mut fake).await, (0, 6));
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 0, 0.6).await;
        three.scalar(&devices[0], 0, 0.0).await;
        assert_eq!(toy_value(&mut fake).await, (0, 12));
    }

    #[tokio::test]
    async fn move_priority_reorders_and_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = Config::default();
        config.remember_mode("Edge", Mode::Priority);
        let (mut fake, handle) = running(config, Some(path.clone())).await;
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 0, 0.6).await;
        assert_eq!(toy_value(&mut fake).await, (0, 12));
        let mut three = V3::connect(handle.listen, "three").await;
        let devices = three.devices().await;
        three.scalar(&devices[0], 0, 0.3).await;
        let up = Control::MovePriority {
            name: "three".into(),
            up: true,
        };
        handle.control.send(up).await.unwrap();
        assert_eq!(toy_value(&mut fake).await, (0, 6));
        assert_eq!(config::load(&path).unwrap().priority, ["three", "four"]);
    }

    #[tokio::test]
    async fn a_config_that_cannot_be_saved_is_noted() {
        let dir = tempfile::tempdir().unwrap();
        let (_fake, handle) = running(Config::default(), Some(dir.path().into())).await;
        handle
            .control
            .send(Control::SetMode(7, Mode::Add))
            .await
            .unwrap();
        let mut notice = handle.notice.clone();
        let noted = notice.wait_for(Option::is_some);
        let notice = tokio::time::timeout(Duration::from_secs(10), noted)
            .await
            .unwrap()
            .unwrap()
            .clone()
            .unwrap();
        assert!(notice.starts_with("cannot write"), "{notice}");
    }

    #[tokio::test]
    async fn upstream_restart_resets_levels() {
        let (fake, mut handle) = running(Config::default(), None).await;
        let addr = fake.addr;
        let four = v4_client(handle.listen, "four").await;
        vibrate(&four, 0, 0.6).await;
        fake.task.abort();
        let down = handle
            .link
            .wait_for(|l| matches!(l, Link::Down(why) if why.starts_with("cannot connect")));
        tokio::time::timeout(Duration::from_secs(10), down)
            .await
            .unwrap()
            .unwrap();
        // Mixed while down, but there is nowhere to send it.
        vibrate(&four, 0, 0.5).await;
        assert!(handle.state.lock().unwrap().mixer.snapshot().is_empty());
        let mut fake = start_on(&addr.to_string(), &[edge(7)]).await;
        connected(&mut handle).await;
        assert!(matches!(
            next_event(&mut fake.events).await,
            ProgramEvent::Connected { .. }
        ));
        let nothing = tokio::time::timeout(Duration::from_millis(300), fake.events.recv()).await;
        assert!(nothing.is_err(), "no level is replayed: {nothing:?}");
        vibrate(&four, 0, 0.25).await;
        assert_eq!(toy_value(&mut fake).await, (0, 5));
    }

    #[tokio::test]
    async fn shutdown_stops_the_listener() {
        let (_fake, handle) = running(Config::default(), None).await;
        let listen = handle.listen;
        tokio::time::timeout(Duration::from_secs(10), handle.shutdown())
            .await
            .expect("shut down in time");
        assert!(tokio::net::TcpStream::connect(listen).await.is_err());
    }

    #[tokio::test]
    async fn listen_address_in_use_is_reported() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = taken.local_addr().unwrap();
        let mut s = settings(addr, None);
        s.listen = addr;
        let err = start(s, Config::default()).await.err().unwrap();
        assert!(
            err.to_string()
                .starts_with(&format!("cannot listen on {addr}: ")),
            "{err}"
        );
    }
}
