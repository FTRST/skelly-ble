# skelly-lib

A Rust library for the **SVI 12 ft Animated Skelly** (`26SV25555`): hold the BLE control link,
bring up the **classic A2DP audio route** that Web Bluetooth cannot open, attest it, **speak through
the box**, and **move the servos** — head, arm, torso/waist.

This is the reusable library crate. It has no UI and no server; an app or an example server depends
on it. All hardware claims below were measured on the box on **2026-12-09**; the raw record lives in
`animated-skelly-ble/docs/HARDWARE_VERIFIED.md`.

## Quick start

```rust
use skelly::{Config, Part, Session};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut s = Session::open(Config::default()).await?;   // BLE held + A2DP route up
    println!("attested: {}", s.attested().label());
    s.speak("Hello from the Rust library")?;                 // no BLE traffic during speech
    s.move_parts(&[Part::Head, Part::Arm, Part::Torso], Duration::from_secs(4)).await?;
    s.close().await;                                         // classic link follows within ~2 s
    Ok(())
}
```

```bash
cargo test                       # 25 tests, no radio permissions, no adapter
cargo test --features ble         # same + compiles the live session
cargo run --features ble --example speak -- "Hello from the Skelly"
cargo run --features ble --example servo -- 01,02,04,07 4   # masks + dwell seconds
```

## What it does

| capability | how |
|---|---|
| **connect** | `Session::open(Config)` — BLE connect, `FD 01`, bond path, `FE 01`, classic connect, OS output, attest |
| **speak** | `Session::speak(text)` — `say` through `Animated Skelly(Live)`; requires `attested: PRESENT`; writes no frames |
| **move servos** | `Session::move_mask(Mask, dwell)` or `move_parts(&[Part], dwell)` — `CA` bitmask + `E1` echo |
| **read state** | `Session::status()` / `attested()` / `log()`; `refresh()` re-reads layers without BLE traffic |
| **scan / select** | `scan(timeout)` → `Discovered { id, name, address, rssi }` for a "Bluetooth check" UI |
| **any command** | `Session::command(cmd, payload, timeout)` — FD/FE/FA/E5/E0/E6/C6/CA + `BB<cmd>` reply |

## Features

- `ble` (off by default) compiles the btleplug link and the live `Session`.
- Without it the crate is pure data: frames, CRC, classifiers, masks — `cargo test` runs with **no
  Bluetooth adapter and no permissions**.
- Examples that need a radio declare `required-features = ["ble"]`.

## Measured behaviour (2026-12-09, on the box)

- Setup with a **retained bond**: BLE connect → `TX AAFD01…D1` / `RX BBFD01…39` → plain connect →
  `Services: 0x800018 < AVRCP A2DP ACL >` → OS output `Animated Skelly(Live)` (`Transport:
  Bluetooth`) → attested `PRESENT`. The clone's speech was heard from the box.
- **Fresh setup** (no bond): the physical MODE 7 s hold exits demo, then a pair with PIN `1234`
  inside the ~7 s window promotes `ACL` → `AVRCP A2DP ACL`. A pair miss returns `error 0x02 (No
  Connection)`. `Config.fresh_pair = true` drives this.
- **Servo masks**: `01` head, `02` arm, `04` torso/waist, `07` all three, `00` none, `FF` every
  part. Each mask moved only its part (user's eyes) and `BBE1` echoed the exact mask back at hex
  `[4:6]`. There is **no per-servo angle command** — the choreography is stored on the box.
- **Pacing**: the firmware replaces, it does not queue; `dwell` paces consecutive writes
  (streaming them 120 ms apart flashes through then blanks).

## Semantics you can rely on

- `Layer` is **three-state**: `UNKNOWN` never collapses into `ABSENT`. Before a session the status
  is all `UNKNOWN`; a backend absent is not a measured absence.
- `speak()` fails closed when `attested` is not `PRESENT`.
- BLE must stay held for the whole session; `close()` releases it and the classic link ends ~2 s later.
- One controller at a time; no timer polling; no extra notify subscriptions beyond `AE02`.

## Layout

```
src/protocol.rs   AA/BB frames, CRC8 0x8C, commands, Part/Mask
src/host.rs       Layer(s), classifiers, attest, Config, Host, MacHost, MockHost
src/ble.rs        btleplug link (AE00/AE01/AE02), FD/FE arm, setup sequence
src/session.rs    Session facade: open/speak/move/status/close
examples/         speak.rs, servo.rs
docs/API.md       full API surface + errors
```

## Platform

The platform host is **macOS** today (`blueutil`, `SwitchAudioSource`, `system_profiler`, `say`).
The pure layer is portable; other platforms implement `Host` and pass it to `Session::open_with`.

## Troubleshooting

- **`… not advertising`**: the box is asleep or in demo — power-cycle / press MODE to wake it.
- **`fresh pair never landed inside the window`**: do the physical MODE 7 s hold while the setup runs
  (it exits demo and opens the ~7 s pairing window).
- **`route not attested (ABSENT)`**: a bare connect gave `ACL` only — the pair is the promoter; set
  `Config.fresh_pair = true` with the 7 s hold.
- **No `BBE1` echo**: the query arrived but the box did not answer in 2 s; `live_action` is `None`
  (the mask was still sent — `sent` is the receipt, the echo is the proof).

## Links

- Protocol, connectivity and the full measured record: `animated-skelly-ble` (`docs/PROTOCOL.md`,
  `docs/HARDWARE_VERIFIED.md`, `docs/OPEN-QUESTIONS.md`).
- Example HTTP server that ingests play payloads: `skelly-example-server`.
- TUI + backend app: `skelly-rs`.

MIT © 2026 FTRST.
