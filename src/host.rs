//! Host-side link + audio-route orchestration for the SVI Animated Skelly.
//!
//! The device is **two radios**: BLE for control (service `AE00`, write `AE01`, notify `AE02`) and
//! classic for audio (A2DP sink named `Animated Skelly(Live)`). The classic radio is *held up by*
//! the BLE link — releasing BLE ends the classic link in ~2 s — so a session must hold BLE for its
//! whole lifetime.
//!
//! The measured setup order (2026-12-09, `animated-skelly-ble/docs/PROTOCOL.md` §4):
//!
//! 1. hold BLE, subscribe `AE02`
//! 2. `FD 01` → `BBFD` (arm the classic radio; also gates bonding)
//! 3. **fresh pair** `Animated Skelly(Live)` with PIN `1234` **inside the ~7 s window** opened by
//!    the physical MODE 7 s hold (a bare connect attaches `ACL` only)
//! 4. `FE 01` → `BBFE` (source select)
//! 5. non-blocking classic connect → device-reported `Services: … AVRCP A2DP ACL`
//! 6. set the OS output to the classic sink and attest it
//! 7. stream; keep BLE held and **silent**
//!
//! Three-state rule (PROTOCOL.md §9): every layer renders `Unknown / Present / Absent` — `Unknown`
//! is never collapsed into `Absent`.
//!
//! The platform adapter here is macOS (`blueutil`, `SwitchAudioSource`, `system_profiler`, `say`);
//! the pure classifier functions are portable and unit-tested with no hardware.

use std::process::Command;
use std::time::Duration;

use crate::protocol::{build_request, CMD_CA};

pub const BLE_NAME: &str = "Animated Skelly";
pub const CLASSIC_MAC: &str = "E8:70:07:EA:CE:87";
pub const CLASSIC_NAME: &str = "Animated Skelly(Live)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Unknown,
    Present,
    Absent,
}

impl Layer {
    pub fn label(self) -> &'static str {
        match self {
            Layer::Unknown => "UNKNOWN",
            Layer::Present => "PRESENT",
            Layer::Absent => "ABSENT",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Layers {
    pub ble: Layer,
    pub classic: Layer,
    pub profiles: Layer,
    pub route: Layer,
    pub attested: Layer,
}

impl Default for Layer {
    fn default() -> Self {
        Layer::Unknown
    }
}

/// Device-reported profile set. `None` while not connected is **Unknown**; connected with no
/// `Services:` line is **Absent** (a bare link with zero profiles, measured).
pub fn classify_profiles(connected: bool, services: Option<&str>) -> Layer {
    if !connected {
        return Layer::Unknown;
    }
    let Some(line) = services else { return Layer::Absent };
    let up = line.to_uppercase();
    if up.contains("A2DP") {
        Layer::Present
    } else if up.contains("ACL") {
        Layer::Absent
    } else {
        Layer::Absent
    }
}

/// The OS output is the sink and the box reports it as a Bluetooth transport.
pub fn classify_route(current_output: &str, target: &str, audio_bt: bool) -> Layer {
    if current_output.trim().is_empty() {
        return Layer::Unknown;
    }
    if current_output.eq_ignore_ascii_case(target) && audio_bt {
        Layer::Present
    } else {
        Layer::Absent
    }
}

/// Combine the four layers. Any `Unknown` keeps the verdict `Unknown`; any `Absent` makes it
/// `Absent`; only all-present is `Present`.
pub fn attest(layers: &Layers) -> Layer {
    if layers.ble == Layer::Unknown
        || layers.classic == Layer::Unknown
        || layers.profiles == Layer::Unknown
        || layers.route == Layer::Unknown
    {
        return Layer::Unknown;
    }
    if layers.ble == Layer::Absent
        || layers.classic == Layer::Absent
        || layers.profiles == Layer::Absent
        || layers.route == Layer::Absent
    {
        return Layer::Absent;
    }
    Layer::Present
}

/// The `CA` frame for a live servo action mask (cluster 0, no name).
pub fn movement_frame(mask: u8) -> Vec<u8> {
    build_request(CMD_CA, &[mask])
}

/// `BBE1` echoes the box's current live action mask at hex offset `[4:6]`.
pub fn parse_live_action_hex(reply_hex: &str) -> Option<u8> {
    if !reply_hex.starts_with("BBE1") || reply_hex.len() < 6 {
        return None;
    }
    u8::from_str_radix(&reply_hex[4..6], 16).ok()
}

#[derive(Debug, Clone)]
pub struct Config {
    pub device_name: String,
    pub classic_mac: String,
    pub classic_name: String,
    pub pin: String,
    /// `true` = unpair then fresh-pair inside the window (first-time setup). `false` = use the
    /// retained bond and a plain connect (later sessions; A2DP attaches at ~+1.1 s).
    pub fresh_pair: bool,
    pub connect_timeout: Duration,
    pub profiles_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            device_name: BLE_NAME.to_string(),
            classic_mac: CLASSIC_MAC.to_string(),
            classic_name: CLASSIC_NAME.to_string(),
            pin: "1234".to_string(),
            fresh_pair: false,
            connect_timeout: Duration::from_secs(15),
            profiles_timeout: Duration::from_secs(12),
        }
    }
}

/// Platform adapter. macOS implementation shells out to the measured tools; a mock exists for
/// tests and demo runs.
pub trait Host: Send + Sync {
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

fn sh(args: &[&str]) -> String {
    match Command::new(args[0]).args(&args[1..]).output() {
        Ok(out) => {
            let mut s = String::from_utf8_lossy(&out.stdout).to_string();
            s.push_str(&String::from_utf8_lossy(&out.stderr));
            s.trim().to_string()
        }
        Err(e) => format!("__ERR__ {e}"),
    }
}

/// Find the `Services:` line inside the `system_profiler SPBluetoothDataType` block for one MAC.
/// Keyed on the **classic MAC**, not the name: the same device also appears as a BLE row.
pub fn services_for_mac(profiler_text: &str, mac: &str) -> Option<String> {
    let needle = mac.to_uppercase();
    let mut idx = profiler_text.find(&needle);
    if idx.is_none() {
        idx = profiler_text.to_lowercase().find(&mac.to_lowercase());
    }
    let i = idx?;
    let block = &profiler_text[i..profiler_text.len().min(i + 400)];
    let j = block.find("Services:")?;
    let line = block[j..].lines().next()?;
    Some(line.trim().to_string())
}

pub fn paired_line(text: &str) -> Option<String> {
    text.lines()
        .find(|l| l.to_lowercase().contains("skelly"))
        .map(|l| l.trim().to_string())
}

pub fn is_connected_flag(text: &str) -> bool {
    text.trim() == "1"
}

pub fn audio_bt_flag(text: &str) -> bool {
    text.contains("Transport: Bluetooth")
}

pub struct MacHost {
    mac: String,
}

impl MacHost {
    pub fn new(mac: &str) -> Self {
        MacHost { mac: mac.to_string() }
    }
    pub fn default_skelly() -> Self {
        MacHost::new(CLASSIC_MAC)
    }
}

impl Host for MacHost {
    fn paired(&self) -> bool {
        paired_line(&sh(&["blueutil", "--paired"])).is_some()
    }

    fn unpair(&self) -> Result<(), String> {
        sh(&["blueutil", "--unpair", &self.mac.to_lowercase()]);
        Ok(())
    }

    fn pair(&self, pin: &str) -> Result<bool, String> {
        let out = sh(&["blueutil", "--pair", &self.mac.to_lowercase(), pin]);
        Ok(!out.contains("Failed") && paired_line(&sh(&["blueutil", "--paired"])).is_some())
    }

    fn connect_nonblocking(&self, timeout: Duration) -> Result<bool, String> {
        // blueutil --connect blocks ~20 s; the box's window is ~7 s, so fire async and poll.
        let mut child = Command::new("blueutil")
            .args(["--connect", &self.mac.to_lowercase()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn blueutil: {e}"))?;
        let start = std::time::Instant::now();
        let mut connected = false;
        while start.elapsed() < timeout {
            if self.is_connected() {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(600));
        }
        let _ = child.kill();
        Ok(connected)
    }

    fn is_connected(&self) -> bool {
        is_connected_flag(&sh(&["blueutil", "--is-connected", &self.mac.to_lowercase()]))
    }

    fn services(&self) -> Option<String> {
        services_for_mac(&self.profiles_raw(), &self.mac)
    }

    fn set_output(&self, name: &str) -> Result<(), String> {
        let out = sh(&["SwitchAudioSource", "-s", name]);
        if out.starts_with("__ERR__") {
            return Err(out);
        }
        Ok(())
    }

    fn current_output(&self) -> String {
        sh(&["SwitchAudioSource", "-c"])
    }

    fn audio_bt(&self) -> bool {
        audio_bt_flag(&sh(&["system_profiler", "SPAudioDataType"]))
    }

    fn speak(&self, text: &str) -> Result<(), String> {
        let out = sh(&["say", "-v", "Samantha", text]);
        if out.starts_with("__ERR__") {
            return Err(out);
        }
        Ok(())
    }

    fn profiles_raw(&self) -> String {
        sh(&["system_profiler", "SPBluetoothDataType"])
    }
}

/// Deterministic adapter for tests and demo runs.
#[derive(Debug, Clone)]
pub struct MockHost {
    pub paired: bool,
    pub connected: bool,
    pub services: Option<String>,
    pub output: String,
    pub audio_bt: bool,
}

impl MockHost {
    pub fn a2dp() -> Self {
        MockHost {
            paired: true,
            connected: true,
            services: Some("Services: 0x800018 < AVRCP A2DP ACL >".to_string()),
            output: CLASSIC_NAME.to_string(),
            audio_bt: true,
        }
    }
    pub fn acl_only() -> Self {
        MockHost {
            paired: true,
            connected: true,
            services: Some("Services: 0x800000 < ACL >".to_string()),
            output: "MacBook Pro Speakers".to_string(),
            audio_bt: false,
        }
    }
}

impl Host for MockHost {
    fn paired(&self) -> bool {
        self.paired
    }
    fn unpair(&self) -> Result<(), String> {
        Ok(())
    }
    fn pair(&self, _pin: &str) -> Result<bool, String> {
        Ok(true)
    }
    fn connect_nonblocking(&self, _timeout: Duration) -> Result<bool, String> {
        Ok(self.connected)
    }
    fn is_connected(&self) -> bool {
        self.connected
    }
    fn services(&self) -> Option<String> {
        self.services.clone()
    }
    fn set_output(&self, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn current_output(&self) -> String {
        self.output.clone()
    }
    fn audio_bt(&self) -> bool {
        self.audio_bt
    }
    fn speak(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }
    fn profiles_raw(&self) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a2dp_services_are_present() {
        assert_eq!(classify_profiles(true, Some("Services: 0x800018 < AVRCP A2DP ACL >")), Layer::Present);
    }

    #[test]
    fn acl_only_services_are_absent() {
        assert_eq!(classify_profiles(true, Some("Services: 0x800000 < ACL >")), Layer::Absent);
    }

    #[test]
    fn connected_without_a_services_line_is_absent_not_unknown() {
        assert_eq!(classify_profiles(true, None), Layer::Absent);
    }

    #[test]
    fn disconnected_profiles_are_unknown() {
        assert_eq!(classify_profiles(false, None), Layer::Unknown);
    }

    #[test]
    fn route_present_only_when_output_matches_and_audio_is_bluetooth() {
        assert_eq!(classify_route(CLASSIC_NAME, CLASSIC_NAME, true), Layer::Present);
        assert_eq!(classify_route("MacBook Pro Speakers", CLASSIC_NAME, true), Layer::Absent);
        assert_eq!(classify_route(CLASSIC_NAME, CLASSIC_NAME, false), Layer::Absent);
        assert_eq!(classify_route("", CLASSIC_NAME, true), Layer::Unknown);
    }

    #[test]
    fn attestation_keeps_unknown_distinct_from_absent() {
        let unknown = Layers { ble: Layer::Present, classic: Layer::Present, profiles: Layer::Unknown, route: Layer::Present, attested: Layer::Unknown };
        assert_eq!(attest(&unknown), Layer::Unknown);
        let absent = Layers { ble: Layer::Present, classic: Layer::Present, profiles: Layer::Absent, route: Layer::Present, attested: Layer::Unknown };
        assert_eq!(attest(&absent), Layer::Absent);
        let present = Layers { ble: Layer::Present, classic: Layer::Present, profiles: Layer::Present, route: Layer::Present, attested: Layer::Unknown };
        assert_eq!(attest(&present), Layer::Present);
    }

    #[test]
    fn services_are_keyed_on_the_classic_mac_not_the_name() {
        let text = "Animated Skelly:\n  Address: E8:70:07:8E:FD:DF\n  Services: 0x400000 < BLE >\nAnimated Skelly(Live):\n  Address: E8:70:07:EA:CE:87\n  Minor Type: Headset\n  Services: 0x800018 < AVRCP A2DP ACL >\n";
        assert_eq!(services_for_mac(text, CLASSIC_MAC).as_deref(), Some("Services: 0x800018 < AVRCP A2DP ACL >"));
    }

    #[test]
    fn a_classic_row_without_services_returns_none() {
        let text = "Animated Skelly(Live):\n  Address: E8:70:07:EA:CE:87\n  Minor Type: Headset\n";
        assert_eq!(services_for_mac(text, CLASSIC_MAC), None);
    }

    #[test]
    fn paired_line_is_found_case_insensitively() {
        assert!(paired_line("address: e8-70-07-ea-ce-87, not connected, paired, name: \"Animated Skelly(Live)\"").is_some());
        assert!(paired_line("Magic Trackpad, connected").is_none());
    }

    #[test]
    fn audio_bt_flag_reads_the_transport_line() {
        assert!(audio_bt_flag("Transport: Bluetooth\n"));
        assert!(!audio_bt_flag("Transport: USB"));
    }

    #[test]
    fn movement_frames_match_the_captured_crc() {
        assert_eq!(crate::protocol::hex(&movement_frame(0x01)), "AACA010000000000000051");
        assert_eq!(crate::protocol::hex(&movement_frame(0x02)), "AACA020000000000000094");
        assert_eq!(crate::protocol::hex(&movement_frame(0x04)), "AACA040000000000000007");
        assert_eq!(crate::protocol::hex(&movement_frame(0x07)), "AACA0700000000000000C2");
    }

    #[test]
    fn live_action_is_read_from_bbe1_offset_4_6() {
        assert_eq!(parse_live_action_hex("BBE10700000000000000..."), Some(7));
        assert_eq!(parse_live_action_hex("BBE1FF..."), Some(0xFF));
        assert_eq!(parse_live_action_hex("BBE5..."), None);
        assert_eq!(parse_live_action_hex("BBE1"), None);
    }

    #[test]
    fn mock_a2dp_state_attests_present() {
        let host = MockHost::a2dp();
        let cfg = Config::default();
        let layers = Layers {
            ble: Layer::Present,
            classic: if host.is_connected() { Layer::Present } else { Layer::Absent },
            profiles: classify_profiles(host.is_connected(), host.services().as_deref()),
            route: classify_route(&host.current_output(), &cfg.classic_name, host.audio_bt()),
            attested: Layer::Unknown,
        };
        assert_eq!(attest(&layers), Layer::Present);
    }
}
