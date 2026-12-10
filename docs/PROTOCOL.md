# Protocol

Concise reference for `skelly-ble`. The raw measured record is in `animated-skelly-ble/docs`
(PROTOCOL.md, HARDWARE_VERIFIED.md); this file is what a user or agent needs to drive the box.

## Two radios, one session

| radio | identity | use |
|---|---|---|
| BLE | local name `Animated Skelly`; service `AE00`, write `AE01`, notify `AE02` | control |
| classic | A2DP sink `Animated Skelly(Live)`, MAC `E8:70:07:EA:CE:87`, PIN `1234` | audio |

The classic link is **held up by the BLE link** — releasing BLE ends it in ~2 s. Hold BLE for the
whole session. One controller at a time; no timer polling; no extra notify subscriptions beyond
`AE02`; **no BLE traffic while streaming audio**.

## Frame format

Requests are exactly **16 bytes**:

```text
AA | cmd (1) | payload (8, zero-padded) | CRC8 (1)
```

Replies: `BB | cmd | payload | CRC8`. `BBE6` (classic name) carries **no CRC**.
CRC8: poly `0x8C` reflected, init `0x00`, no xorout, LSB-first, over everything before the CRC.

Canonical frames:

```text
AAFD0100000000000000D1  → BBFD01000000000000000039   arm classic
AAFE010000000000000024  → BBFE01000000000000000072   source = classic
AAE10000000000000000D7  → BBE1<mask>01C03CFF56…       live params
AACA010000000000000051  → BBCA…                       servo mask 01 (head)
AACA020000000000000094                                 mask 02 (arm)
AACA040000000000000007                                 mask 04 (torso)
AACA0700000000000000C2                                 mask 07 (all)
AACAFF00000000000000CF                                 mask FF (every part)
AACA000000000000000012                                 mask 00 (none)
AAE5000000000000000075  → BBE5<volume>…                volume read
```

## Commands used by this crate

| cmd | direction | meaning |
|---|---|---|
| `FD` | → | arm classic radio (`01`); gates bonding |
| `FE` | → | audio source: `00` device music, `01` classic/phone |
| `CA` | → | servo action bitmask: `01` head, `02` arm, `04` torso, `07` all, `FF` every part |
| `E1` | → | live params; reply `BBE1` echoes the live mask at hex `[4:6]` |
| `E5` | → | volume read; reply `BBE5` carries it |
| `FA` | → | set volume 0–100 |
| `E6` | → | classic name (reply no CRC) |
| `C6` | → | play stored file by serial |
| `E0` | → | device info |
| `D0` | → | stored-file list |

## Session sequence (`Session::open`)

1. BLE connect by local name, subscribe `AE02`.
2. `FD 01`, wait `BBFD` (3 s).
3. **bond path:** retained bond → plain connect. **fresh path:** unpair, `FD 01`, pair PIN `1234`
   up to 4 attempts inside the ~7 s window opened by the physical **MODE 7 s hold** (exits demo).
4. `FE 01`, wait `BBFE`.
5. Non-blocking classic connect (poll `blueutil --is-connected`).
6. Poll `system_profiler` for the `Services:` line on the **classic MAC** until `A2DP` appears.
7. If profiles `PRESENT`: `SwitchAudioSource -s "Animated Skelly(Live)"`.
8. Read current output + `Transport: Bluetooth` → layers `ble/classic/profiles/route` → `attest`.

Profile strings: `Services: 0x800018 < AVRCP A2DP ACL >` = audio-capable; `0x800000 < ACL >` =
control-only (a bare connect without the pair).

## Servo semantics

The `CA` payload is a bitmask; the box's choreography is stored internally. `01/02/04/07` each
moved only the named part (hardware, 2026-12-09). `E1` replies with `BBE1` whose byte at `[4:6]`
is the **live mask** — the readback proof, like `BBE5` for volume. There is no angle command.

Pacing: the firmware **replaces** an action, it does not queue. Send one mask, hold `dwell`, then
the next; streaming masks 120 ms apart flashes through then blanks.

## Three-state rule

Every layer is `PRESENT / UNKNOWN / ABSENT`. `UNKNOWN` (not measured) must never collapse into
`ABSENT`. `attested = PRESENT` only when all four layers are present; `speak` fails closed
otherwise.
