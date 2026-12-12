//! The side programs connect to: a websocket listener that gives each
//! connection its own Buttplug server holding the mirror devices, and reports
//! what each program does.

use std::sync::Arc;

use buttplug_core::message::StartScanningV0;
use buttplug_core::message::serializer::{ButtplugMessageSerializer, ButtplugSerializedMessage};
use buttplug_server::device::ServerDeviceManagerBuilder;
use buttplug_server::message::ButtplugServerMessageVariant;
use buttplug_server::message::serializer::ButtplugServerJSONSerializer;
use buttplug_server::message::spec_enums::ButtplugCheckedClientMessageV4;
use buttplug_server::{ButtplugServer, ButtplugServerBuilder};
use buttplug_server_device_config::DeviceConfigurationManager;
use futures::stream::{BoxStream, SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use crate::mirror::upstream_index;
use crate::mixer::{ClientId, OutputKey};

/// What a program did, tagged with its connection.
#[derive(Clone, Debug, PartialEq)]
pub enum ProgramEvent {
    /// The program finished its handshake and gave its name.
    Connected { client: ClientId, name: String },
    /// The program set an output, in device steps. Stop sends zeros.
    Output {
        client: ClientId,
        key: OutputKey,
        value: i32,
    },
    /// The program's connection closed.
    Disconnected { client: ClientId },
}

/// The current mirror configuration; each new connection takes a copy.
pub type Mirrors = watch::Receiver<Arc<DeviceConfigurationManager>>;

/// Accepts program connections forever, numbering them from 1, and serves
/// each one on its own task.
pub async fn serve(listener: TcpListener, mirrors: Mirrors, events: mpsc::Sender<ProgramEvent>) {
    let mut client: ClientId = 0;
    // The connections belong to this future: dropping it closes them all.
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                // A failed accept (out of file handles, say) is skipped.
                accepted.into_iter().for_each(|(stream, _)| {
                    client += 1;
                    let dcm = mirrors.borrow().clone();
                    connections.spawn(run_connection(client, stream, dcm, events.clone()));
                });
            }
            Some(_) = connections.join_next() => {}
        }
    }
}

type Sink = SplitSink<WebSocketStream<TcpStream>, Message>;
type Source = SplitStream<WebSocketStream<TcpStream>>;

/// One program: its own Buttplug server and device manager, so the output
/// observations are this program's alone.
async fn run_connection(
    client: ClientId,
    stream: TcpStream,
    dcm: Arc<DeviceConfigurationManager>,
    events: mpsc::Sender<ProgramEvent>,
) {
    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let dm = ServerDeviceManagerBuilder::new_with_arc(dcm)
        .add_simulated_devices_if_configured()
        .emit_output_observations(true)
        .finish()
        .expect("a device manager for simulated devices");
    // Make the mirrors exist before the program asks, whether or not it scans.
    let _ = dm
        .parse_message(ButtplugCheckedClientMessageV4::StartScanning(
            StartScanningV0::default(),
        ))
        .await;
    let server = ButtplugServerBuilder::new(dm)
        .name("buttplug-mixer")
        .finish()
        .expect("a server");
    let dm = server.device_manager();
    let observations = server
        .output_observation_stream()
        .expect("observations are turned on")
        .filter_map(move |obs| {
            let info = dm.device_info(obs.device_index);
            let address = info.map(|i| i.identifier().address().clone());
            let key = output_key(address.as_deref(), obs.feature_index, &obs.output_type);
            let value = obs.value.round() as i32;
            let event = key.map(|key| ProgramEvent::Output { client, key, value });
            futures::future::ready(event)
        })
        .boxed();
    let (sink, source) = ws.split();
    let mut connection = Connection {
        client,
        server: &server,
        serializer: ButtplugServerJSONSerializer::default(),
        sink,
        source,
        server_events: server.event_stream().boxed(),
        observations,
        events,
        announced: false,
    };
    while let Flow::Continue = connection.step().await {}
    // The socket and the observations stay open until the end.
    let Connection {
        sink: _sink,
        source: _source,
        server_events,
        observations: _observations,
        events,
        ..
    } = connection;
    // Stop forwarding server events first: the library's teardown DeviceList
    // cannot be converted for v3 programs, and the program has gone anyway.
    drop(server_events);
    let _ = server.disconnect().await;
    let _ = server.shutdown().await;
    let _ = events.send(ProgramEvent::Disconnected { client }).await;
}

/// Whether a connection goes on after a step.
enum Flow {
    Continue,
    Stop,
}

/// A program's connection while it is open.
struct Connection<'a> {
    client: ClientId,
    server: &'a ButtplugServer,
    serializer: ButtplugServerJSONSerializer,
    sink: Sink,
    source: Source,
    server_events: BoxStream<'a, ButtplugServerMessageVariant>,
    observations: BoxStream<'a, ProgramEvent>,
    events: mpsc::Sender<ProgramEvent>,
    /// Whether `Connected` has been reported yet.
    announced: bool,
}

impl Connection<'_> {
    /// Handles whichever comes first: a frame from the program, an event from
    /// its server, or an output observation. Stops when the program has gone.
    async fn step(&mut self) -> Flow {
        tokio::select! {
            frame = self.source.next() => {
                let text = match frame {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return Flow::Stop,
                    Some(Ok(_)) => return Flow::Continue,
                };
                let Ok(messages) = self
                    .serializer
                    .deserialize(&ButtplugSerializedMessage::Text(text.to_string()))
                else {
                    return Flow::Continue;
                };
                for message in messages {
                    let (Ok(reply) | Err(reply)) = self.server.parse_message(message).await;
                    if !self.announced && let Some(name) = self.server.client_name() {
                        self.announced = true;
                        let event = ProgramEvent::Connected { client: self.client, name };
                        let _ = self.events.send(event).await;
                    }
                    send(&mut self.sink, &self.serializer, reply).await;
                }
            }
            Some(event) = self.server_events.next() => {
                send(&mut self.sink, &self.serializer, event).await;
            }
            Some(output) = self.observations.next() => {
                let _ = self.events.send(output).await;
            }
        }
        Flow::Continue
    }
}

async fn send(
    sink: &mut Sink,
    serializer: &ButtplugServerJSONSerializer,
    msg: ButtplugServerMessageVariant,
) {
    let _ = sink.send(frame(serializer.serialize(&[msg]))).await;
}

fn frame(msg: ButtplugSerializedMessage) -> Message {
    match msg {
        ButtplugSerializedMessage::Text(text) => Message::Text(text.into()),
        ButtplugSerializedMessage::Binary(bytes) => Message::Binary(bytes.into()),
    }
}

/// The output a mirror device's observation is about.
fn output_key(address: Option<&str>, feature: u32, output: &str) -> Option<OutputKey> {
    Some(OutputKey {
        toy: upstream_index(address?)?,
        feature,
        output: output.to_owned(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mirror::{FeatureDescription, ToyDescription, build_mirror_config};
    use buttplug_client::device::{ClientDeviceCommandValue, ClientDeviceOutputCommand};
    use buttplug_client::{
        ButtplugClient, ButtplugClientEvent, connector::ButtplugRemoteClientConnector,
        serializer::ButtplugClientJSONSerializer,
    };
    use buttplug_core::message::OutputType;
    use buttplug_transport_websocket_tungstenite::ButtplugWebsocketClientTransport;
    use futures::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use std::net::SocketAddr;
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;
    use tokio_tungstenite::connect_async;
    use tokio_tungstenite::tungstenite::Message;

    pub(crate) fn edge(index: u32) -> ToyDescription {
        ToyDescription {
            index,
            name: "Edge".into(),
            features: (0..2)
                .map(|i| FeatureDescription {
                    index: i,
                    description: format!("Motor {i}"),
                    outputs: vec![(OutputType::Vibrate, 0..=20)],
                })
                .collect(),
        }
    }

    pub(crate) struct Fake {
        pub addr: SocketAddr,
        pub mirrors: watch::Sender<Arc<DeviceConfigurationManager>>,
        pub events: mpsc::Receiver<ProgramEvent>,
        pub task: tokio::task::JoinHandle<()>,
    }

    /// A listener on a free localhost port serving mirrors of `toys`.
    pub(crate) async fn start(toys: &[ToyDescription]) -> Fake {
        start_on("127.0.0.1:0", toys).await
    }

    /// A listener on `addr` serving mirrors of `toys`.
    pub(crate) async fn start_on(addr: &str, toys: &[ToyDescription]) -> Fake {
        let listener = TcpListener::bind(addr).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (mirrors, rx) = watch::channel(Arc::new(build_mirror_config(toys)));
        let (tx, events) = mpsc::channel(256);
        let task = tokio::spawn(serve(listener, rx, tx));
        Fake {
            addr,
            mirrors,
            events,
            task,
        }
    }

    pub(crate) async fn next_event(events: &mut mpsc::Receiver<ProgramEvent>) -> ProgramEvent {
        tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .expect("an event in time")
            .expect("the listener is running")
    }

    pub(crate) async fn v4_client(addr: SocketAddr, name: &str) -> ButtplugClient {
        let client = ButtplugClient::new(name);
        let connector = ButtplugRemoteClientConnector::<_, ButtplugClientJSONSerializer>::new(
            ButtplugWebsocketClientTransport::new_insecure_connector(&format!("ws://{addr}")),
        );
        let mut client_events = Box::pin(client.event_stream());
        client.connect(connector).await.expect("connect");
        // The handshake's device list arrives as an event.
        while !matches!(
            client_events.next().await,
            Some(ButtplugClientEvent::DeviceListReceived)
        ) {}
        client
    }

    pub(crate) async fn vibrate(client: &ButtplugClient, feature: u32, level: f64) {
        let device = client.devices().into_values().next().expect("a device");
        device.device_features()[&feature]
            .run_output(&ClientDeviceOutputCommand::Vibrate(
                ClientDeviceCommandValue::Percent(level),
            ))
            .await
            .expect("vibrate");
    }

    type Ws = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// A raw spec v3 program, as the C# library speaks it.
    pub(crate) struct V3 {
        ws: Ws,
        id: u64,
    }

    impl V3 {
        pub(crate) async fn connect(addr: SocketAddr, name: &str) -> V3 {
            let (ws, _) = connect_async(format!("ws://{addr}")).await.unwrap();
            let mut v3 = V3 { ws, id: 0 };
            v3.send(
                "RequestServerInfo",
                json!({"ClientName": name, "MessageVersion": 3}),
            )
            .await;
            v3
        }

        /// Sends one message and returns the reply to it, skipping events.
        pub(crate) async fn send(&mut self, kind: &str, mut fields: Value) -> Value {
            self.id += 1;
            fields["Id"] = json!(self.id);
            let text = json!([{ kind: fields }]).to_string();
            self.ws.send(Message::Text(text.into())).await.unwrap();
            loop {
                let frame = self.ws.next().await.unwrap().unwrap();
                let reply: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                let body = reply[0].as_object().unwrap().values().next().unwrap();
                if body["Id"] == json!(self.id) {
                    return reply[0].clone();
                }
            }
        }

        pub(crate) async fn devices(&mut self) -> Vec<Value> {
            let list = self.send("RequestDeviceList", json!({})).await;
            list["DeviceList"]["Devices"].as_array().unwrap().clone()
        }

        pub(crate) async fn scalar(&mut self, device: &Value, index: u32, level: f64) {
            let reply = self
                .send(
                    "ScalarCmd",
                    json!({
                        "DeviceIndex": device["DeviceIndex"],
                        "Scalars": [{"Index": index, "Scalar": level, "ActuatorType": "Vibrate"}]
                    }),
                )
                .await;
            assert!(reply.get("Ok").is_some(), "{reply}");
        }

        pub(crate) async fn close(mut self) {
            self.ws.close(None).await.unwrap();
        }
    }

    fn output(client: ClientId, feature: u32, value: i32) -> ProgramEvent {
        ProgramEvent::Output {
            client,
            key: OutputKey {
                toy: 7,
                feature,
                output: "Vibrate".into(),
            },
            value,
        }
    }

    #[tokio::test]
    async fn v4_program_sees_mirrors_and_its_output_is_reported() {
        let mut fake = start(&[edge(7)]).await;
        let client = v4_client(fake.addr, "four").await;
        let device = client.devices().into_values().next().unwrap();
        assert_eq!(device.name(), "Edge");
        assert_eq!(device.device_features().len(), 2);
        assert_eq!(
            next_event(&mut fake.events).await,
            ProgramEvent::Connected {
                client: 1,
                name: "four".into()
            }
        );
        vibrate(&client, 1, 0.5).await;
        assert_eq!(next_event(&mut fake.events).await, output(1, 1, 10));
    }

    #[tokio::test]
    async fn v3_program_scalar_cmd_is_reported() {
        let mut fake = start(&[edge(7)]).await;
        let mut v3 = V3::connect(fake.addr, "three").await;
        let devices = v3.devices().await;
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0]["DeviceName"], "Edge");
        assert_eq!(
            devices[0]["DeviceMessages"]["ScalarCmd"][0]["StepCount"],
            20
        );
        v3.scalar(&devices[0], 0, 0.5).await;
        assert_eq!(
            next_event(&mut fake.events).await,
            ProgramEvent::Connected {
                client: 1,
                name: "three".into()
            }
        );
        assert_eq!(next_event(&mut fake.events).await, output(1, 0, 10));
    }

    #[tokio::test]
    async fn two_programs_are_reported_separately() {
        let mut fake = start(&[edge(7)]).await;
        let first = v4_client(fake.addr, "one").await;
        next_event(&mut fake.events).await;
        let mut second = V3::connect(fake.addr, "two").await;
        next_event(&mut fake.events).await;
        vibrate(&first, 0, 0.25).await;
        assert_eq!(next_event(&mut fake.events).await, output(1, 0, 5));
        let devices = second.devices().await;
        second.scalar(&devices[0], 0, 0.5).await;
        assert_eq!(next_event(&mut fake.events).await, output(2, 0, 10));
    }

    #[tokio::test]
    async fn closing_without_stop_reports_disconnected() {
        let mut fake = start(&[edge(7)]).await;
        let mut v3 = V3::connect(fake.addr, "three").await;
        let devices = v3.devices().await;
        v3.scalar(&devices[0], 0, 0.5).await;
        next_event(&mut fake.events).await;
        next_event(&mut fake.events).await;
        v3.close().await;
        assert_eq!(
            next_event(&mut fake.events).await,
            ProgramEvent::Disconnected { client: 1 }
        );
    }

    #[tokio::test]
    async fn dropped_socket_reports_disconnected() {
        let mut fake = start(&[edge(7)]).await;
        let v3 = V3::connect(fake.addr, "three").await;
        next_event(&mut fake.events).await;
        drop(v3);
        assert_eq!(
            next_event(&mut fake.events).await,
            ProgramEvent::Disconnected { client: 1 }
        );
    }

    #[tokio::test]
    async fn new_connections_see_the_current_mirrors() {
        let fake = start(&[]).await;
        let mut before = V3::connect(fake.addr, "before").await;
        assert!(before.devices().await.is_empty());
        fake.mirrors
            .send(Arc::new(build_mirror_config(&[edge(7)])))
            .unwrap();
        let mut after = V3::connect(fake.addr, "after").await;
        assert_eq!(after.devices().await.len(), 1);
        assert!(before.devices().await.is_empty());
    }

    #[tokio::test]
    async fn bad_websocket_handshake_does_not_stop_the_listener() {
        let fake = start(&[edge(7)]).await;
        let mut tcp = tokio::net::TcpStream::connect(fake.addr).await.unwrap();
        tcp.write_all(b"not http\r\n\r\n").await.unwrap();
        drop(tcp);
        let mut v3 = V3::connect(fake.addr, "three").await;
        assert_eq!(v3.devices().await.len(), 1);
    }

    #[tokio::test]
    async fn unparseable_and_binary_frames_are_ignored() {
        let fake = start(&[edge(7)]).await;
        let mut v3 = V3::connect(fake.addr, "three").await;
        v3.ws.send(Message::Text("not json".into())).await.unwrap();
        v3.ws
            .send(Message::Binary(vec![1, 2, 3].into()))
            .await
            .unwrap();
        assert_eq!(v3.devices().await.len(), 1);
    }

    #[tokio::test]
    async fn server_events_reach_the_program() {
        let fake = start(&[edge(7)]).await;
        let mut v3 = V3::connect(fake.addr, "three").await;
        let scan = json!([{"StartScanning": {"Id": 99}}]).to_string();
        v3.ws.send(Message::Text(scan.into())).await.unwrap();
        let mut seen = vec![];
        while !seen.iter().any(|t: &String| t.contains("ScanningFinished")) {
            seen.push(
                v3.ws
                    .next()
                    .await
                    .unwrap()
                    .unwrap()
                    .into_text()
                    .unwrap()
                    .to_string(),
            );
        }
    }

    #[tokio::test]
    async fn stopping_the_listener_closes_its_connections() {
        let fake = start(&[edge(7)]).await;
        let mut v3 = V3::connect(fake.addr, "three").await;
        fake.task.abort();
        let end = tokio::time::timeout(Duration::from_secs(10), v3.ws.next()).await;
        let closed = matches!(end, Ok(None | Some(Err(_)) | Some(Ok(Message::Close(_)))));
        assert!(closed, "{end:?}");
    }

    #[test]
    fn serialized_messages_become_frames() {
        let text = frame(ButtplugSerializedMessage::Text("[]".into()));
        assert_eq!(text, Message::Text("[]".into()));
        let binary = frame(ButtplugSerializedMessage::Binary(vec![1]));
        assert_eq!(binary, Message::Binary(vec![1].into()));
    }

    #[tokio::test]
    async fn commands_for_a_toy_without_a_mirror_address_are_not_reported() {
        assert_eq!(output_key(None, 0, "Vibrate"), None);
        assert_eq!(
            output_key(Some("mirror:4"), 1, "Vibrate"),
            Some(OutputKey {
                toy: 4,
                feature: 1,
                output: "Vibrate".into()
            })
        );
    }
}
