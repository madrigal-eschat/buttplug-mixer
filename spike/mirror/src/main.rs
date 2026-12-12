//! Throwaway test for approach A: a Buttplug server, built on buttplug_server, that mirrors the
//! devices of an upstream Buttplug server and forwards every output command to it.
//!
//! Usage: mixer <upstream ws url> <listen port>

use std::{str::FromStr, sync::Arc, time::Duration};

use buttplug_client::{
  ButtplugClient,
  ButtplugClientDevice,
  connector::ButtplugRemoteClientConnector,
  device::{ClientDeviceCommandValue, ClientDeviceOutputCommand},
  serializer::ButtplugClientJSONSerializer,
};
use buttplug_core::message::{
  DeviceFeatureOutput,
  OutputType,
  StartScanningV0,
  serializer::{ButtplugMessageSerializer, ButtplugSerializedMessage},
};
use buttplug_server::{
  ButtplugServerBuilder,
  device::{ServerDeviceManager, ServerDeviceManagerBuilder},
  message::{
    ButtplugServerMessageVariant,
    serializer::ButtplugServerJSONSerializer,
    spec_enums::ButtplugCheckedClientMessageV4,
  },
};
use buttplug_server_device_config::{
  BaseDeviceIdentifier,
  DeviceConfigurationManager,
  ProtocolCommunicationSpecifier,
  RangeWithLimit,
  ServerDeviceDefinitionBuilder,
  ServerDeviceFeature,
  ServerDeviceFeatureOutput,
  ServerDeviceFeatureOutputPositionProperties,
  ServerDeviceFeatureOutputValueProperties,
  SimulatedDeviceConfigEntry,
  SimulatedSpecifier,
  load_protocol_configs,
};
use buttplug_transport_websocket_tungstenite::ButtplugWebsocketClientTransport;
use futures::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const MIRROR_PREFIX: &str = "mirror:";

#[tokio::main]
async fn main() {
  let args: Vec<String> = std::env::args().collect();
  let upstream_url = args.get(1).cloned().unwrap_or("ws://127.0.0.1:12345".into());
  let port: u16 = args.get(2).map(|p| p.parse().unwrap()).unwrap_or(12346);

  // 1. Be an ordinary client of the real server.
  let upstream = Arc::new(ButtplugClient::new("buttplug-mixer spike"));
  let connector = ButtplugRemoteClientConnector::<_, ButtplugClientJSONSerializer>::new(
    ButtplugWebsocketClientTransport::new_insecure_connector(&upstream_url),
  );
  upstream.connect(connector).await.expect("connect upstream");
  upstream.start_scanning().await.expect("scan upstream");
  tokio::time::sleep(Duration::from_secs(2)).await;
  let _ = upstream.stop_scanning().await;
  let devices = upstream.devices();
  println!(
    "[upstream] connected to {:?}, {} device(s)",
    upstream.server_name(),
    devices.len()
  );
  for d in devices.values() {
    println!("[upstream]   #{} {} features={}", d.index(), d.name(), d.device_features().len());
  }

  // 2. Describe one mirror device per upstream device, as a "simulated" device of the server lib.
  let dcm = Arc::new(build_mirror_config(&devices));

  // 3. Accept many websocket clients; each gets its own ButtplugServer (handshake, spec version)
  //    and its own ServerDeviceManager holding the mirror devices.
  let listener = TcpListener::bind(("127.0.0.1", port)).await.expect("bind");
  println!("[mixer] listening on ws://127.0.0.1:{port}");
  let mut conn_id = 0u32;
  loop {
    let (stream, peer) = listener.accept().await.expect("accept");
    conn_id += 1;
    let id = conn_id;
    let dcm = dcm.clone();
    let upstream = upstream.clone();
    tokio::spawn(async move {
      let ws = match tokio_tungstenite::accept_async(stream).await {
        Ok(ws) => ws,
        Err(e) => {
          println!("[conn {id}] websocket handshake failed from {peer}: {e}");
          return;
        }
      };
      println!("[conn {id}] websocket open from {peer}");
      run_connection(id, ws, dcm, upstream).await;
      println!("[conn {id}] closed");
    });
  }
}

fn build_mirror_config(
  devices: &std::collections::BTreeMap<u32, ButtplugClientDevice>,
) -> DeviceConfigurationManager {
  let mut builder = load_protocol_configs(&None, &None, false).expect("built-in device config");
  let mut sims = vec![];
  for d in devices.values() {
    let ident = format!("buttplug-mixer-{}", d.index());
    builder.communication_specifier(
      "simulated",
      &[ProtocolCommunicationSpecifier::Simulated(SimulatedSpecifier::new(&ident))],
    );
    let mut def = ServerDeviceDefinitionBuilder::new(d.name(), &Uuid::new_v4());
    for (index, feature) in d.device_features() {
      let f = feature.feature();
      let outputs: Vec<ServerDeviceFeatureOutput> = OUTPUT_TYPES
        .iter()
        .filter_map(|t| f.get_output(*t).and_then(mirror_output))
        .collect();
      def.add_feature(&ServerDeviceFeature::new(
        *index,
        f.description().clone(),
        Uuid::new_v4(),
        None,
        None,
        outputs.into(),
        Default::default(),
      ));
    }
    builder.base_device_definition(
      &BaseDeviceIdentifier::new_with_identifier("simulated", &ident),
      Arc::new(def.finish()),
    );
    sims.push(SimulatedDeviceConfigEntry {
      identifier: ident,
      display_name: Some(d.name().clone()),
      address: format!("{MIRROR_PREFIX}{}", d.index()),
    });
  }
  builder.add_simulated_devices(sims);
  builder.finish().expect("mirror device config")
}

const OUTPUT_TYPES: [OutputType; 8] = [
  OutputType::Vibrate,
  OutputType::Rotate,
  OutputType::Oscillate,
  OutputType::Constrict,
  OutputType::Temperature,
  OutputType::Led,
  OutputType::Spray,
  OutputType::Position,
];

fn mirror_output(o: &DeviceFeatureOutput) -> Option<ServerDeviceFeatureOutput> {
  let value = |p: &buttplug_core::message::DeviceFeatureOutputValueProperties| {
    ServerDeviceFeatureOutputValueProperties::new(RangeWithLimit::new(p.value().clone()), false)
  };
  Some(match o {
    DeviceFeatureOutput::Vibrate(p) => ServerDeviceFeatureOutput::Vibrate(value(p)),
    DeviceFeatureOutput::Rotate(p) => ServerDeviceFeatureOutput::Rotate(value(p)),
    DeviceFeatureOutput::Oscillate(p) => ServerDeviceFeatureOutput::Oscillate(value(p)),
    DeviceFeatureOutput::Constrict(p) => ServerDeviceFeatureOutput::Constrict(value(p)),
    DeviceFeatureOutput::Temperature(p) => ServerDeviceFeatureOutput::Temperature(value(p)),
    DeviceFeatureOutput::Led(p) => ServerDeviceFeatureOutput::Led(value(p)),
    DeviceFeatureOutput::Spray(p) => ServerDeviceFeatureOutput::Spray(value(p)),
    DeviceFeatureOutput::Position(p) => ServerDeviceFeatureOutput::Position(
      ServerDeviceFeatureOutputPositionProperties::new(
        RangeWithLimit::new(p.value().clone()),
        false,
        false,
      ),
    ),
    // Not needed for the throwaway test.
    DeviceFeatureOutput::HwPositionWithDuration(_) => return None,
  })
}

async fn run_connection(
  id: u32,
  ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
  dcm: Arc<DeviceConfigurationManager>,
  upstream: Arc<ButtplugClient>,
) {
  let dm: ServerDeviceManager = ServerDeviceManagerBuilder::new_with_arc(dcm)
    .add_simulated_devices_if_configured()
    .emit_output_observations(true)
    .finish()
    .expect("device manager");
  // Make the mirror devices exist before the client asks, whether or not it scans.
  let _ = dm
    .parse_message(ButtplugCheckedClientMessageV4::StartScanning(StartScanningV0::default()))
    .await;
  let server = Arc::new(
    ButtplugServerBuilder::new(dm)
      .name("buttplug-mixer spike")
      .finish()
      .expect("server"),
  );

  // Every output command a client's message turns into, tagged with this connection.
  let obs_server = server.clone();
  let fwd_upstream = upstream.clone();
  let forward = tokio::spawn(async move {
    let dm = obs_server.device_manager();
    let mut observations =
      Box::pin(obs_server.output_observation_stream().expect("observations"));
    while let Some(obs) = observations.next().await {
      let upstream_index = dm
        .device_info(obs.device_index)
        .and_then(|i| i.identifier().address().strip_prefix(MIRROR_PREFIX)?.parse::<u32>().ok());
      let Some(upstream_index) = upstream_index else { continue };
      let Some(device) = fwd_upstream.devices().get(&upstream_index).cloned() else { continue };
      let Some(feature) = device.device_features().get(&obs.feature_index).cloned() else {
        continue;
      };
      let output_type = OutputType::from_str(&obs.output_type).expect("output type");
      let cmd = ClientDeviceOutputCommand::from_command_value(
        output_type,
        &ClientDeviceCommandValue::Steps(obs.value as i32),
      )
      .expect("command");
      let result = feature.run_output(&cmd).await;
      println!(
        "[conn {id}] mirror dev {} feat {} {} = {} -> upstream dev {} : {:?}",
        obs.device_index, obs.feature_index, obs.output_type, obs.value, upstream_index, result
      );
    }
  });

  let serializer = Arc::new(ButtplugServerJSONSerializer::default());
  let (mut sink, mut source) = ws.split();
  let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<ButtplugServerMessageVariant>(64);

  let mut events = Box::pin(server.event_stream());
  let ev_tx = out_tx.clone();
  let events_task = tokio::spawn(async move {
    while let Some(ev) = events.next().await {
      if ev_tx.send(ev).await.is_err() {
        break;
      }
    }
  });

  let ser = serializer.clone();
  let writer = tokio::spawn(async move {
    while let Some(msg) = out_rx.recv().await {
      if let ButtplugSerializedMessage::Text(t) = ser.serialize(&[msg]) {
        println!("[conn {id}] -> {t}");
        if sink.send(Message::Text(t.into())).await.is_err() {
          break;
        }
      }
    }
  });

  while let Some(Ok(frame)) = source.next().await {
    let Message::Text(text) = frame else { continue };
    println!("[conn {id}] <- {text}");
    let msgs = match serializer.deserialize(&ButtplugSerializedMessage::Text(text.to_string())) {
      Ok(m) => m,
      Err(e) => {
        println!("[conn {id}] bad message: {e:?}");
        continue;
      }
    };
    for msg in msgs {
      let reply = match server.parse_message(msg).await {
        Ok(r) | Err(r) => r,
      };
      if let Some(v) = server.spec_version() {
        print!("[conn {id}] (spec {v}) ");
      }
      println!();
      let _ = out_tx.send(reply).await;
    }
  }
  // Client gone: the server library stops this connection's devices, which emits zero levels.
  let _ = server.disconnect().await;
  let _ = server.shutdown().await;
  tokio::time::sleep(Duration::from_millis(200)).await;
  events_task.abort();
  writer.abort();
  forward.abort();
}
