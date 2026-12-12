//! The side toward the real server (Intiface Central): an ordinary Buttplug
//! client that reads the toys and drives their outputs.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use buttplug_client::device::{ClientDeviceCommandValue, ClientDeviceOutputCommand};
use buttplug_client::{
    ButtplugClient, ButtplugClientDevice, ButtplugClientEvent,
    connector::ButtplugRemoteClientConnector, serializer::ButtplugClientJSONSerializer,
};
use buttplug_core::message::OutputType;
use buttplug_transport_websocket_tungstenite::ButtplugWebsocketClientTransport;
use futures::{Stream, StreamExt};

use crate::mirror::{FeatureDescription, ToyDescription};
use crate::mixer::Change;

/// The output types the mixer forwards. Linear outputs with a duration are
/// left out (plan decision 8).
const FORWARDED: [OutputType; 8] = [
    OutputType::Vibrate,
    OutputType::Rotate,
    OutputType::Oscillate,
    OutputType::Constrict,
    OutputType::Temperature,
    OutputType::Led,
    OutputType::Spray,
    OutputType::Position,
];

/// What happened upstream that the mixer must act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpstreamEvent {
    /// A toy was added or removed.
    ToysChanged,
    /// The server went away.
    Disconnected,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UpstreamError(String);

impl fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A connection to the real server.
pub struct Upstream {
    client: Arc<ButtplugClient>,
}

impl Upstream {
    /// Connects as `buttplug-mixer`, waits for the server's device list, and
    /// scans for `scan_for` so toys switched on now are found too.
    pub async fn connect(url: &str, scan_for: Duration) -> Result<Upstream, UpstreamError> {
        let failed = |e: buttplug_client::ButtplugClientError| {
            UpstreamError(format!("cannot connect to {url}: {e}"))
        };
        let client = Arc::new(ButtplugClient::new("buttplug-mixer"));
        let mut events = Box::pin(client.event_stream());
        let connector = ButtplugRemoteClientConnector::<_, ButtplugClientJSONSerializer>::new(
            ButtplugWebsocketClientTransport::new_insecure_connector(url),
        );
        client.connect(connector).await.map_err(failed)?;
        // The handshake's device list arrives as an event.
        while !matches!(
            events.next().await,
            Some(ButtplugClientEvent::DeviceListReceived)
        ) {}
        client.start_scanning().await.map_err(failed)?;
        let scanner = client.clone();
        tokio::spawn(async move {
            tokio::time::sleep(scan_for).await;
            let _ = scanner.stop_scanning().await;
        });
        Ok(Upstream { client })
    }

    pub fn server_name(&self) -> Option<String> {
        self.client.server_name()
    }

    /// The toys the server has now, by index.
    pub fn toys(&self) -> Vec<ToyDescription> {
        self.client.devices().values().map(describe).collect()
    }

    /// Toy changes and the server going away. Subscribe before reading
    /// `toys` so no change falls between the two.
    pub fn events(&self) -> impl Stream<Item = UpstreamEvent> + Send + 'static {
        self.client
            .event_stream()
            .filter_map(|e| futures::future::ready(upstream_event(&e)))
    }

    /// Sets one output of one toy, in device steps.
    pub async fn send(&self, change: &Change) -> Result<(), UpstreamError> {
        let key = &change.key;
        let devices = self.client.devices();
        let device = devices
            .get(&key.toy)
            .ok_or(UpstreamError(format!("no toy {}", key.toy)))?;
        let feature = device
            .device_features()
            .get(&key.feature)
            .cloned()
            .ok_or(UpstreamError(format!(
                "toy {} has no feature {}",
                key.toy, key.feature
            )))?;
        let output = OutputType::from_str(&key.output)
            .map_err(|_| UpstreamError(format!("unknown output type {}", key.output)))?;
        let value = ClientDeviceCommandValue::Steps(change.value);
        let command = ClientDeviceOutputCommand::from_command_value(output, &value)
            .map_err(|e| UpstreamError(e.to_string()))?;
        feature
            .run_output(&command)
            .await
            .map_err(|e| UpstreamError(format!("upstream refused: {e}")))
    }
}

/// The upstream event a client event means, if any.
fn upstream_event(event: &ButtplugClientEvent) -> Option<UpstreamEvent> {
    match event {
        ButtplugClientEvent::DeviceAdded(_) | ButtplugClientEvent::DeviceRemoved(_) => {
            Some(UpstreamEvent::ToysChanged)
        }
        ButtplugClientEvent::ServerDisconnect => Some(UpstreamEvent::Disconnected),
        _ => None,
    }
}

/// A toy's description: its display name if the user gave one, and the
/// features that have forwarded outputs.
pub fn describe(device: &ButtplugClientDevice) -> ToyDescription {
    let features = device
        .device_features()
        .iter()
        .map(|(index, feature)| {
            let f = feature.feature();
            let outputs = FORWARDED
                .iter()
                .filter_map(|t| f.get_output_limits(*t).map(|l| (*t, l.step_limit())))
                .map(|(t, r)| (t, r.start()..=r.end()))
                .collect();
            FeatureDescription {
                index: *index,
                description: f.description().clone(),
                outputs,
            }
        })
        .filter(|f| !f.outputs.is_empty())
        .collect();
    let name = device.display_name().as_ref().unwrap_or(device.name());
    ToyDescription {
        index: device.index(),
        name: name.clone(),
        features,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downstream::ProgramEvent;
    use crate::downstream::tests::{edge, next_event, start};
    use crate::mixer::OutputKey;

    async fn connected(addr: std::net::SocketAddr) -> Upstream {
        Upstream::connect(&format!("ws://{addr}"), Duration::from_millis(50))
            .await
            .expect("connect")
    }

    fn change(toy: u32, feature: u32, output: &str, value: i32) -> Change {
        Change {
            key: OutputKey {
                toy,
                feature,
                output: output.into(),
            },
            value,
        }
    }

    #[tokio::test]
    async fn reads_the_toys_with_names_features_and_ranges() {
        let fake = start(&[edge(7)]).await;
        let upstream = connected(fake.addr).await;
        assert_eq!(upstream.server_name().as_deref(), Some("buttplug-mixer"));
        assert_eq!(upstream.toys(), vec![edge(7)]);
    }

    #[tokio::test]
    async fn send_reaches_the_toy_in_steps() {
        let mut fake = start(&[edge(7)]).await;
        let upstream = connected(fake.addr).await;
        assert!(matches!(
            next_event(&mut fake.events).await,
            ProgramEvent::Connected { .. }
        ));
        upstream.send(&change(7, 1, "Vibrate", 7)).await.unwrap();
        assert_eq!(
            next_event(&mut fake.events).await,
            ProgramEvent::Output {
                client: 1,
                key: change(7, 1, "Vibrate", 0).key,
                value: 7
            }
        );
    }

    #[tokio::test]
    async fn sending_to_what_is_not_there_is_an_error() {
        let fake = start(&[edge(7)]).await;
        let upstream = connected(fake.addr).await;
        let cases = [
            (change(8, 0, "Vibrate", 1), "no toy 8"),
            (change(7, 5, "Vibrate", 1), "toy 7 has no feature 5"),
            (change(7, 0, "Wiggle", 1), "unknown output type Wiggle"),
            (change(7, 0, "HwPositionWithDuration", 1), "Cannot use"),
            (change(7, 0, "Rotate", 1), "upstream refused"),
        ];
        for (c, message) in cases {
            let err = upstream.send(&c).await.unwrap_err().to_string();
            assert!(err.contains(message), "{err} lacks {message}");
        }
    }

    #[tokio::test]
    async fn scan_window_ends_without_disturbing_the_connection() {
        let mut fake = start(&[edge(7)]).await;
        let upstream = Upstream::connect(&format!("ws://{}", fake.addr), Duration::ZERO)
            .await
            .unwrap();
        next_event(&mut fake.events).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        upstream.send(&change(7, 0, "Vibrate", 3)).await.unwrap();
        assert!(matches!(
            next_event(&mut fake.events).await,
            ProgramEvent::Output { value: 3, .. }
        ));
    }

    #[tokio::test]
    async fn connect_to_nothing_is_an_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let err = Upstream::connect(&format!("ws://{addr}"), Duration::ZERO)
            .await
            .err()
            .expect("no server there");
        assert!(err.to_string().starts_with("cannot connect"), "{err}");
    }

    #[tokio::test]
    async fn server_going_away_is_an_event() {
        let fake = start(&[edge(7)]).await;
        let upstream = connected(fake.addr).await;
        let mut events = Box::pin(upstream.events());
        fake.task.abort();
        // The client also reports each toy as removed, before or after.
        let disconnected =
            async { while events.next().await != Some(UpstreamEvent::Disconnected) {} };
        tokio::time::timeout(Duration::from_secs(10), disconnected)
            .await
            .expect("a Disconnected event");
    }

    #[test]
    fn device_changes_and_disconnects_are_the_only_events() {
        use ButtplugClientEvent as E;
        assert_eq!(
            upstream_event(&E::ServerDisconnect),
            Some(UpstreamEvent::Disconnected)
        );
        assert_eq!(upstream_event(&E::ScanningFinished), None);
        assert_eq!(upstream_event(&E::PingTimeout), None);
    }

    #[tokio::test]
    async fn new_toys_are_an_event() {
        // A toy appearing upstream reaches the client as DeviceAdded.
        let fake = start(&[edge(7)]).await;
        let upstream = connected(fake.addr).await;
        let device = upstream.client.devices().into_values().next().unwrap();
        assert_eq!(
            upstream_event(&ButtplugClientEvent::DeviceAdded(device.clone())),
            Some(UpstreamEvent::ToysChanged)
        );
        assert_eq!(
            upstream_event(&ButtplugClientEvent::DeviceRemoved(device)),
            Some(UpstreamEvent::ToysChanged)
        );
    }
}
