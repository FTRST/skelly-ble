//! Move body groups on one live session. Masks: `01` head, `02` arm, `04` torso, `07` all.
//!
//! Run: `cargo run --features ble --example servo -- 01,02,04,07 4`
//! (mask list, dwell seconds)

use skelly_ble::{Config, Mask, Session};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let masks: Vec<u8> = args
        .first()
        .map(|s| s.split(',').filter_map(|m| u8::from_str_radix(m.trim(), 16).ok()).collect())
        .filter(|v: &Vec<u8>| !v.is_empty())
        .unwrap_or_else(|| vec![0x01, 0x02, 0x04, 0x07]);
    let dwell_s: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);

    let mut s = Session::open(Config::default()).await?;
    println!("attested: {}", s.attested().label());
    for mask in masks {
        let echo = s.move_mask(Mask(mask), Duration::from_secs(dwell_s)).await?;
        println!(
            "mask {:02X} ({}) → sent {} · box live_action={}",
            echo.mask,
            echo.label,
            echo.sent,
            echo.live_action.map(|m| format!("{m:02X}")).unwrap_or_else(|| "?".into())
        );
    }
    s.close().await;
    Ok(())
}
