//! Speak through the Skelly's A2DP sink. Brings the route up, speaks, releases BLE.
//!
//! Run: `cargo run --features ble --example speak -- "Hello from the Skelly library"`

use skelly_ble::{Config, Layer, Session};

#[tokio::main]
async fn main() -> Result<(), String> {
    let text = std::env::args().nth(1).unwrap_or_else(|| "Hello from the Skelly library".to_string());
    let mut s = Session::open(Config::default()).await?;
    println!("attested: {}", s.attested().label());
    for line in s.log() {
        println!("{line}");
    }
    if s.attested() == Layer::Present {
        s.speak(&text)?;
        println!("spoke: {text}");
    } else {
        println!("route not attested — not speaking");
    }
    s.close().await;
    println!("closed");
    Ok(())
}
