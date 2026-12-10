//! The live session facade: one `open()` brings up BLE + the classic A2DP route, then
//! `speak()` and `move_parts()`/`move_mask()` work on that same session. `close()` releases BLE,
//! which ends the classic link within ~2 s.
//!
//! Invariants (measured, `animated-skelly-ble/docs/PROTOCOL.md`):
//! - hold BLE for the whole session; releasing it kills the classic link
//! - **no BLE traffic while streaming audio** — `speak()` writes no frames
//! - one controller at a time; no timer polling
//! - servo writes are paced by the dwell — the firmware replaces, it does not queue

use std::time::Duration;

use crate::ble::{start, Setup};
use crate::host::{Config, Host, Layer, Layers, MacHost, parse_live_action_hex};
use crate::protocol::{CMD_CA, CMD_E1, Mask, Part};

/// A read-only view of the session's five layers plus the raw profile/output evidence.
#[derive(Debug, Clone)]
pub struct Status {
    pub layers: Layers,
    pub services: Option<String>,
    pub output: String,
    pub audio_bt: bool,
}

impl Status {
    pub fn attested(&self) -> Layer {
        self.layers.attested
    }

    /// `ble/classic/profiles/route/attested` labels, in that order.
    pub fn labels(&self) -> [(&'static str, &'static str); 5] {
        [
            ("ble", self.layers.ble.label()),
            ("classic", self.layers.classic.label()),
            ("profiles", self.layers.profiles.label()),
            ("route", self.layers.route.label()),
            ("attested", self.layers.attested.label()),
        ]
    }
}

/// The result of one servo action: the frame sent, the `E1` query, and the box's `BBE1` echo.
#[derive(Debug, Clone)]
pub struct MoveEcho {
    pub mask: u8,
    pub label: String,
    pub sent: String,
    pub query: String,
    pub reply: Option<String>,
    pub live_action: Option<u8>,
}

/// A live Skelly session. Created with `Session::open` (or `open_with` for a custom host).
pub struct Session {
    host: Box<dyn Host>,
    cfg: Config,
    setup: Setup,
    log: Vec<String>,
}

impl Session {
    /// Bring up BLE + the classic audio route on the default macOS host.
    pub async fn open(cfg: Config) -> Result<Session, String> {
        Session::open_with(Box::new(MacHost::default_skelly()), cfg).await
    }

    /// Same, with an injected `Host` (tests, other platforms).
    pub async fn open_with(host: Box<dyn Host>, cfg: Config) -> Result<Session, String> {
        let setup = start(host.as_ref(), &cfg).await?;
        let log = setup.log.clone();
        Ok(Session { host, cfg, setup, log })
    }

    pub fn status(&self) -> Status {
        Status {
            layers: self.setup.layers.clone(),
            services: self.setup.services.clone(),
            output: self.setup.output.clone(),
            audio_bt: self.setup.audio_bt,
        }
    }

    pub fn attested(&self) -> Layer {
        self.setup.layers.attested
    }

    pub fn log(&self) -> &[String] {
        &self.log
    }

    /// Re-read the layers from the host (cheap; no BLE traffic).
    pub fn refresh(&mut self) {
        self.setup.refresh(self.host.as_ref(), &self.cfg);
    }

    /// Speak through the box's A2DP sink. Requires an attested route; **writes no BLE frames**.
    pub fn speak(&self, text: &str) -> Result<(), String> {
        if self.setup.layers.attested != Layer::Present {
            return Err(format!(
                "route not attested ({}) — bring it up before speaking",
                self.setup.layers.attested.label()
            ));
        }
        self.host.speak(text)
    }

    /// Send one `CA` action mask, hold `dwell`, then read the box's live action back via `E1`.
    pub async fn move_mask(&mut self, mask: Mask, dwell: Duration) -> Result<MoveEcho, String> {
        if self.setup.layers.ble != Layer::Present {
            return Err("no live BLE link — open the session first".into());
        }
        let sent = self.setup.ble.write(CMD_CA, &[mask.bits()]).await?;
        std::thread::sleep(dwell);
        let query = self.setup.ble.write(CMD_E1, &[]).await?;
        let reply = self.setup.ble.wait_reply(CMD_E1, Duration::from_secs(2)).await;
        let live_action = reply.as_deref().and_then(parse_live_action_hex);
        self.log.push(format!(
            "TX {sent} ({}) · TX {query} · RX {} · live_action={}",
            mask.label(),
            reply.clone().unwrap_or_else(|| "none".into()),
            live_action.map(|m| format!("{m:02X}")).unwrap_or_else(|| "?".into())
        ));
        Ok(MoveEcho {
            mask: mask.bits(),
            label: mask.label(),
            sent,
            query,
            reply,
            live_action,
        })
    }

    /// Move several body groups in order, pacing each write by `dwell` (firmware replaces, no queue).
    pub async fn move_parts(&mut self, parts: &[Part], dwell: Duration) -> Result<Vec<MoveEcho>, String> {
        let mut out = Vec::new();
        for part in parts {
            out.push(self.move_mask(Mask(part.bit()), dwell).await?);
        }
        Ok(out)
    }

    /// Release BLE; the classic link follows within ~2 s.
    pub async fn close(&mut self) {
        self.setup.ble.disconnect().await;
        self.log.push("BLE released — the classic link follows within ~2 s".into());
    }

    /// Send one arbitrary command frame and wait for its `BB<cmd>` reply (console parity:
    /// FD/FE/FA/E5/E0/E6/C6/CA all go through the same seam).
    pub async fn command(&mut self, cmd: u8, payload: &[u8], timeout: Duration) -> Result<crate::ble::CommandReply, String> {
        if self.setup.layers.ble != Layer::Present {
            return Err("no live BLE link — open the session first".into());
        }
        let frame = self.setup.ble.write(cmd, payload).await?;
        let reply = self.setup.ble.wait_reply(cmd, timeout).await;
        self.log.push(format!("TX {frame} · RX {}", reply.clone().unwrap_or_else(|| "none".into())));
        Ok(crate::ble::CommandReply { frame, reply })
    }
}
