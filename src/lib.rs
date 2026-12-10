//! # skelly
//!
//! A Rust library for the **SVI 12 ft Animated Skelly** (`26SV25555`): hold the BLE control link,
//! bring up the classic A2DP audio route (which Web Bluetooth cannot open), attest it, **speak
//! through the box**, and **move the servos** (head, arm, torso/waist).
//!
//! ```ignore
//! use skelly_ble::{Config, Session, Part, Mask};
//! use std::time::Duration;
//!
//! # async fn demo() -> Result<(), String> {
//! let mut s = Session::open(Config::default()).await?;
//! s.speak("Hello from the Rust library")?;
//! s.move_parts(&[Part::Head, Part::Arm, Part::Torso], Duration::from_secs(4)).await?;
//! s.close().await;
//! # Ok(()) }
//! ```
//!
//! (Run with `--features ble`; the snippet is `ignore` so `cargo test` stays radio-free.)
//!
//! ## Reference server
//!
//! A public WebSocket + HTTP reference implementation lives at
//! <https://github.com/FTRST/skelly-example-server>. It owns the connection status, servo masks, TTS
//! over `/stream`, and JSON payload replay, and depends on this crate (`skelly-ble = "0.1"`). Use it
//! as the starting point for a service that drives the box.
//!
//! ## Features
//!
//! - `ble` (off by default) compiles the btleplug link and the live [`Session`]. Without it the
//!   crate is pure data: frames, CRC, classifiers, masks — all unit-testable with no radio.
//! - `cargo test` therefore runs with **no Bluetooth adapter and no permissions**.
//!
//! ## What is measured vs. what is not
//!
//! Every hardware claim in this crate was measured on the box on 2026-12-09:
//! BLE + `FD 01` + a retained bond + connect → `AVRCP A2DP ACL`; OS output
//! `Animated Skelly(Live)` with `Transport: Bluetooth`; `say` heard from the box. Servo masks
//! `01` head, `02` arm, `04` torso, `07` all three, confirmed by eye, with `BBE1` echoing the
//! mask back. The full record is in `animated-skelly-ble/docs/HARDWARE_VERIFIED.md`.
//!
//! The platform host is macOS (`blueutil`, `SwitchAudioSource`, `system_profiler`, `say`).
//! The pure layer is portable; other platforms implement [`Host`].

pub mod host;
pub mod protocol;

#[cfg(feature = "ble")]
pub mod ble;
#[cfg(feature = "ble")]
pub mod session;

pub use host::{
    attest, classify_profiles, classify_route, movement_frame, parse_live_action_hex, Config, Host,
    Layer, Layers, MacHost, MockHost, BLE_NAME, CLASSIC_MAC, CLASSIC_NAME,
};
pub use protocol::{build_request, crc8, hex, parse_reply, unhex, Mask, Part, Reply, CMD_CA, CMD_C6, CMD_D0, CMD_E0, CMD_E1, CMD_E5, CMD_E6, CMD_FA, CMD_FD, CMD_FE};

#[cfg(feature = "ble")]
pub use ble::{scan, BleLink, CommandReply, Discovered};
#[cfg(feature = "ble")]
pub use session::{MoveEcho, Session, Status};
