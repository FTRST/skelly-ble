# API

Everything below is public unless marked internal. Feature `ble` gates the live half (`ble`,
`session`); without it only `protocol` and `host` compile.

## `Config`

```rust
pub struct Config {
    pub device_name: String,     // "Animated Skelly" (BLE local name)
    pub classic_mac: String,     // "E8:70:07:EA:CE:87"
    pub classic_name: String,    // "Animated Skelly(Live)" (A2DP sink)
    pub pin: String,             // "1234"
    pub fresh_pair: bool,        // true = unpair + fresh pair inside the MODE window
    pub connect_timeout: Duration,   // 15 s
    pub profiles_timeout: Duration,  // 12 s
}
```

`Config::default()` uses a retained bond (`fresh_pair = false`) and a plain connect. Set
`fresh_pair = true` for a first-time / unbonded setup; it requires the physical MODE 7 s hold while
`open()` runs.

## `Session` (feature `ble`)

| method | signature | meaning |
|---|---|---|
| open | `async fn open(Config) -> Result<Session, String>` | default macOS host; runs the full setup, BLE held |
| open_with | `async fn open_with(Box<dyn Host>, Config) -> Result<Session, String>` | injected host (tests / other platforms) |
| speak | `fn speak(&str) -> Result<(), String>` | TTS through the attested sink; **no BLE frames** |
| move_mask | `async fn move_mask(Mask, Duration) -> Result<MoveEcho, String>` | `CA` write, dwell, `E1` query, `BBE1` echo |
| move_parts | `async fn move_parts(&[Part], Duration) -> Result<Vec<MoveEcho>, String>` | one `move_mask` per part, paced |
| status | `fn status() -> Status` | layers + services + output + audio_bt |
| attested | `fn attested() -> Layer` | combined verdict |
| refresh | `fn refresh()` | re-read layers from the host; no BLE traffic |
| log | `fn log() -> &[String]` | the setup + action transcript |
| command | `async fn command(cmd, payload, timeout) -> Result<CommandReply, String>` | any `AA` frame (FD/FE/FA/E5/E0/E6/C6/CA) + its `BB<cmd>` reply — console parity |
| close | `async fn close()` | release BLE; classic link ends ~2 s later |

`scan(timeout: Duration) -> Result<Vec<Discovered>, String>` (free function) lists advertising
peripherals for the UI's "Bluetooth check": `Discovered { id, name, address, rssi, tx_power,
services, manufacturer_ids }`. `id` is the CoreBluetooth UUID (macOS reports
`00:00:00:00:00:00` as the address, so key on `id`). `manufacturer_ids` are Bluetooth SIG company
IDs (0x004C Apple, 0x00C4 LG Electronics, 0x05D6 Zhuhai Jieli); `services` are advertised UUIDs.

Errors are plain strings, actionable:

- `"Animated Skelly not advertising"` — asleep/demo; wake the box.
- `"no BBFD ack after FD 01"` — the arm did not answer.
- `"fresh pair never landed inside the window — do the physical MODE 7 s hold while this runs"`
- `"route not attested (ABSENT) — bring it up before speaking"`
- `"no live BLE link — open the session first"`
- `"write AE01: …"` / `"no BBE1 reply"` (the latter is not an error; `live_action` is `None`)

## `MoveEcho`

```rust
pub struct MoveEcho {
    pub mask: u8,
    pub label: String,        // "head", "head+arm+torso/waist"
    pub sent: String,         // "AACA010000000000000051"
    pub query: String,        // "AAE10000000000000000D7"
    pub reply: Option<String>,// "BBE1…" or None
    pub live_action: Option<u8>, // box's echo of the mask
}
```

`sent` is the write receipt; `live_action` is the **proof** (box's own `BBE1` echo). The mask still
moved the parts even if the echo is missing — the echo is a readback, not an ack.

## `Part` and `Mask` (always compiled)

```rust
enum Part { Head, Arm, Torso }     // bit() = 0x01 / 0x02 / 0x04
struct Mask(pub u8);                // NONE 00, HEAD 01, ARM 02, TORSO 04, ALL 07, EVERY_PART FF
Mask::of(&[Part]) -> Mask
Mask::label() -> String
```

No per-servo angle exists. The bitmask selects **which body groups** perform the stored
choreography.

## `Status`

```rust
pub struct Status { layers: Layers, services: Option<String>, output: String, audio_bt: bool }
Status::attested() -> Layer
Status::labels() -> [(&'static str, &'static str); 5]  // ble/classic/profiles/route/attested
```

## `Layer` / `Layers` / classifiers

```rust
enum Layer { Unknown, Present, Absent }  // label() -> "UNKNOWN"/"PRESENT"/"ABSENT"
struct Layers { ble, classic, profiles, route, attested }
classify_profiles(connected, services) -> Layer
classify_route(current_output, target, audio_bt) -> Layer
attest(&Layers) -> Layer
```

Three-state rule: any `Unknown` keeps the verdict `Unknown`; any `Absent` makes it `Absent`; only
all-present is `Present`.

## `Host` (platform seam)

```rust
trait Host {
    fn paired(&self) -> bool;
    fn unpair(&self) -> Result<(), String>;
    fn pair(&self, pin: &str) -> Result<bool, String>;
    fn connect_nonblocking(&self, timeout: Duration) -> Result<bool, String>;
    fn is_connected(&self) -> bool;
    fn services(&self) -> Option<String>;
    fn set_output(&self, name: &str) -> Result<(), String>;
    fn current_output(&self) -> String;
    fn audio_bt(&self) -> bool;
    fn speak(&self, text: &str) -> Result<(), String>;
    fn profiles_raw(&self) -> String;
}
```

`MacHost::default_skelly()` shells out to `blueutil`, `SwitchAudioSource`, `system_profiler`,
`say`. `MockHost::a2dp()` / `MockHost::acl_only()` are deterministic test adapters.

## Protocol

```rust
crc8(&[u8]) -> u8                          // poly 0x8C reflected, init 0, LSB-first
build_request(cmd, payload) -> Vec<u8>     // AA + cmd + payload padded to 8 + CRC
parse_reply(&[u8]) -> Option<Reply>        // BBE6 has no CRC (crc_ok = None)
hex / unhex
CMD_FD, CMD_FE, CMD_CA, CMD_E1, CMD_E0, CMD_E5, CMD_E6, CMD_FA, CMD_C6, CMD_D0
```

`build_request(CMD_CA, &[0x01])` → `AACA010000000000000051`; `build_request(CMD_FD, &[0x01])` →
`AAFD0100000000000000D1`. Both are unit-tested against captured frames.

## Measured setup sequence (`open`)

1. BLE connect by local name, subscribe `AE02`.
2. `FD 01` → wait `BBFD` (3 s).
3. Retained bond → plain connect; fresh → unpair, `FD 01`, `pair PIN 1234` (up to 4 attempts
   inside the window).
4. `FE 01` → wait `BBFE`.
5. Non-blocking classic connect (`blueutil --connect` fired async, polled).
6. Poll `system_profiler` for `Services:` on the **classic MAC** until `A2DP` appears (12 s).
7. If profiles `PRESENT`: `SwitchAudioSource -s "Animated Skelly(Live)"`.
8. Read output + `Transport:` → build five layers → `attest`.

## Reference server

**[`skelly-example-server`](https://github.com/FTRST/skelly-example-server)** — a public WebSocket +
HTTP service built on this crate. It owns `/scan`, `/connect`, `/disconnect`, `/status`, `/cmd`,
`/move`, `/speak`, `/play`, and the `/stream` WebSocket. Use it as the reference for a running
service; this crate is the library it calls.
