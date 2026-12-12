//! v3 test client: a raw websocket speaking Buttplug message spec v3 as JSON.
//! Usage: v3client <ws url> <level 0..1> <hold seconds>

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[tokio::main]
async fn main() {
  let args: Vec<String> = std::env::args().collect();
  let url = args.get(1).cloned().unwrap_or("ws://127.0.0.1:12346".into());
  let level: f64 = args.get(2).map(|a| a.parse().unwrap()).unwrap_or(0.3);
  let hold: u64 = args.get(3).map(|a| a.parse().unwrap()).unwrap_or(4);

  let (mut ws, _) = connect_async(&url).await.expect("connect");
  let send = async |v: Value, ws: &mut _| {
    let text = json!([v]).to_string();
    println!("[v3] -> {text}");
    let ws: &mut tokio_tungstenite::WebSocketStream<_> = ws;
    ws.send(Message::Text(text.into())).await.unwrap();
    loop {
      let Some(Ok(Message::Text(t))) = ws.next().await else { panic!("closed") };
      println!("[v3] <- {t}");
      let reply: Value = serde_json::from_str(&t).unwrap();
      // Skip events (Id 0) until the reply to our message arrives.
      let msg = reply[0].as_object().unwrap().values().next().unwrap().clone();
      if msg["Id"] != 0 {
        return reply;
      }
    }
  };

  send(json!({"RequestServerInfo": {"Id": 1, "ClientName": "v3 test client (raw JSON)", "MessageVersion": 3}}), &mut ws).await;
  let list = send(json!({"RequestDeviceList": {"Id": 2}}), &mut ws).await;
  let devices = list[0]["DeviceList"]["Devices"].as_array().cloned().unwrap_or_default();
  let mut id = 3;
  for d in &devices {
    let index = d["DeviceIndex"].clone();
    let scalars: Vec<Value> = d["DeviceMessages"]["ScalarCmd"]
      .as_array()
      .cloned()
      .unwrap_or_default()
      .iter()
      .enumerate()
      .map(|(i, a)| json!({"Index": i, "Scalar": level, "ActuatorType": a["ActuatorType"]}))
      .collect();
    send(json!({"ScalarCmd": {"Id": id, "DeviceIndex": index, "Scalars": scalars}}), &mut ws).await;
    id += 1;
  }
  tokio::time::sleep(Duration::from_secs(hold)).await;
  for d in &devices {
    send(json!({"StopDeviceCmd": {"Id": id, "DeviceIndex": d["DeviceIndex"]}}), &mut ws).await;
    id += 1;
  }
  ws.close(None).await.ok();
  println!("[v3] closed");
}
