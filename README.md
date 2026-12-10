# skelly-ble

Rust control for the **SVI 12 ft Animated Skelly** (`26SV25555`): hold the BLE link, bring up the
**classic A2DP audio route** (which Web Bluetooth cannot open), attest it, **speak through the box**,
and **move the servos** (head, arm, torso/waist).

One session owns both radios: BLE for control, classic A2DP for audio. `Session::open` runs the
measured setup; `speak` emits through the sink; `move_parts` sends the servo mask. Releasing BLE
ends the audio link in ~2 s, so the session must stay open.

## Install

```toml
[dependencies]
skelly-ble = "0.1"          # default feature "ble" includes the live session
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

```rust
use skelly_ble::{Config, Part, Session};
use std::time::Duration;

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut s = Session::open(Config::default()).await?;
    println!("attested: {}", s.attested().label());
    s.speak("Hello from the Skelly")?;                     // no BLE frames during speech
    s.move_parts(&[Part::Head, Part::Arm, Part::Torso], Duration::from_secs(4)).await?;
    s.close().await;
    Ok(())
}
```

## API in one table

| call | what it does |
|---|---|
| `Session::open(Config)` | BLE connect → `FD 01` → bond/fresh pair → `FE 01` → classic connect → OS output → five-layer attest |
| `Session::speak(text)` | TTS through `Animated Skelly(Live)`; requires `attested == PRESENT`; writes no BLE frames |
| `Session::move_mask(Mask, dwell)` | `CA` action mask, hold, `E1` query → box's `BBE1` echo |
| `Session::move_parts(&[Part], dwell)` | same, one group at a time (head / arm / torso) |
| `Session::command(cmd, payload, timeout)` | any `AA` frame (FD/FE/FA/E5/E0/E6/C6/CA) + its `BB` reply |
| `Session::status()` / `attested()` / `log()` | layers, verdict, transcript |
| `Session::close()` | release BLE (audio follows in ~2 s) |
| `scan(timeout)` | advertising devices `{ id, name, address, rssi, tx_power, services, manufacturer_ids }` |

`Part`: `Head` (`0x01`), `Arm` (`0x02`), `Torso` (`0x04`). `Mask`: `HEAD`, `ARM`, `TORSO`,
`ALL` (`07`), `EVERY_PART` (`FF`), `NONE` (`00`). There is **no per-servo angle command** — the mask
selects which body groups perform the choreography stored on the box.

## Reference server

A public, runnable example that uses this crate:
**[`skelly-example-server`](https://github.com/FTRST/skelly-example-server)** — a WebSocket + HTTP
service that owns connection status (`/scan`, `/connect`, `/disconnect`, `/status`), servo masks
(`/move`, `cmd CA`), TTS (`/speak`, streamed), and JSON payload replay (`/play`). Start there if you
want a service rather than a library call.

## Features

- **`ble` (default)** — btleplug link + live `Session`.
- `--no-default-features` — pure protocol data (frames, CRC, masks, classifiers), no radio:
  `cargo test --no-default-features` needs no Bluetooth adapter or permissions.

## Protocol at a glance

BLE service `AE00`, write `AE01`, notify `AE02` (`0000ae01/02-0000-1000-8000-00805f9b34fb`).
Frames are **16 bytes**: `AA | cmd | payload (8) | CRC8`. CRC8 is poly `0x8C` reflected, init `0`,
LSB-first. Replies are `BB | cmd | payload | CRC` (`BBE6` is the only no-CRC reply).
Commands: `FD` arm classic, `FE` source select, `CA` servo mask, `E1` live parameters,
`E5` volume read, `E6` classic name, `FA` set volume, `C6` play stored file, `E0` info, `D0` list.

Full detail: [`docs/PROTOCOL.md`](docs/PROTOCOL.md) · [`docs/API.md`](docs/API.md).

## Measured on hardware (2026-12-09)

- Retained bond: BLE connect → `AAFD01…D1`/`BBFD01…39` → plain connect → `Services: 0x800018
  < AVRCP A2DP ACL >` → OS output `Animated Skelly(Live)` → `PRESENT`; speech heard from the box.
- Fresh setup: MODE 7 s hold exits demo, then pair PIN `1234` inside the ~7 s window promotes
  `ACL` → `AVRCP A2DP ACL`; a miss returns `error 0x02 (No Connection)`.
- Servos: `01` head, `02` arm, `04` torso, `07` all moved only their part; `BBE1[4:6]` echoed the
  mask. Writes are paced by `dwell` (the firmware replaces, it does not queue).
- `scan` identified the box by manufacturer ID `0x05D6` (Zhuhai Jieli) because macOS reports
  `00:00:00:00:00:00` as the BLE address.

## Platform

macOS host (`blueutil`, `SwitchAudioSource`, `system_profiler`, `say`) is implemented. The pure
layer is portable: implement `Host` and call `Session::open_with`.

## Troubleshooting

- `… not advertising` → box asleep/demo; press MODE or power-cycle.
- `fresh pair never landed` → do the physical MODE 7 s hold while `open()` runs.
- `route not attested (ABSENT)` → bare connect gave `ACL` only; use `Config.fresh_pair = true`
  with the hold.
- no `BBE1` echo → the mask was still sent; `live_action` is `None`.

## License

MIT © 2026 FTRST. Protocol and measured evidence: `animated-skelly-ble`.
