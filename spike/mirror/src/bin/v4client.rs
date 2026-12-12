//! v4 test client: buttplug_client 10 (the version dev-events-haptics-bridge uses).
//! Usage: v4client <ws url> <level 0..1> <hold seconds>

use std::time::Duration;

use buttplug_client_v10::{
  ButtplugClient,
  connector::ButtplugRemoteClientConnector,
  device::{ClientDeviceCommandValue, ClientDeviceOutputCommand},
  serializer::ButtplugClientJSONSerializer,
};
use buttplug_transport_v10::ButtplugWebsocketClientTransport;

#[tokio::main]
async fn main() {
  let args: Vec<String> = std::env::args().collect();
  let url = args.get(1).cloned().unwrap_or("ws://127.0.0.1:12346".into());
  let level: f64 = args.get(2).map(|a| a.parse().unwrap()).unwrap_or(0.6);
  let hold: u64 = args.get(3).map(|a| a.parse().unwrap()).unwrap_or(4);

  let client = ButtplugClient::new("v4 test client (buttplug_client 10)");
  let connector = ButtplugRemoteClientConnector::<_, ButtplugClientJSONSerializer>::new(
    ButtplugWebsocketClientTransport::new_insecure_connector(&url),
  );
  client.connect(connector).await.expect("connect");
  println!("[v4] connected to {:?}", client.server_name());
  client.start_scanning().await.expect("scan");
  tokio::time::sleep(Duration::from_millis(500)).await;
  for d in client.devices().values() {
    println!("[v4] device #{} {:?} features={}", d.index(), d.name(), d.device_features().len());
    for f in d.device_features().values() {
      let r = f
        .run_output(&ClientDeviceOutputCommand::Vibrate(ClientDeviceCommandValue::Percent(level)))
        .await;
      println!("[v4] vibrate feature {} at {level}: {r:?}", f.feature_index());
    }
  }
  tokio::time::sleep(Duration::from_secs(hold)).await;
  for d in client.devices().values() {
    println!("[v4] stop device #{}: {:?}", d.index(), d.stop().await);
  }
  client.disconnect().await.expect("disconnect");
  println!("[v4] disconnected");
}
