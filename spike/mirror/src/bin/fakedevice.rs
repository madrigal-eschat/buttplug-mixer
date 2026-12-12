//! Test device for the upstream engine's websocket device manager. Registers as an Aneros-protocol
//! toy (two motors) and prints every byte packet the engine writes to it.
//! Usage: fakedevice <device websocket url>

use futures::{SinkExt, StreamExt};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[tokio::main]
async fn main() {
  let url = std::env::args().nth(1).unwrap_or("ws://127.0.0.1:54817".into());
  let (mut ws, _) = connect_async(&url).await.expect("connect to device manager");
  let hello = r#"{"identifier":"spike-aneros","address":"spike-aneros-1","version":0}"#;
  ws.send(Message::Text(hello.into())).await.unwrap();
  println!("[device] registered: {hello}");
  while let Some(Ok(msg)) = ws.next().await {
    match msg {
      Message::Binary(b) => {
        let motor = b.first().map(|x| x.wrapping_sub(0xF1));
        println!("[device] write {:02X?} (motor {:?}, speed {:?}/127)", &b[..], motor, b.get(1));
      }
      other => println!("[device] {other:?}"),
    }
  }
  println!("[device] closed");
}
