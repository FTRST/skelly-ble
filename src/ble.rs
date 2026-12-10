//! BLE control link (btleplug). Subscribe `AE02` before writing; write `AE01` without response;
//! the `BB…` notification is the ACK.
//!
//! Only compiled with the `ble` feature, so `cargo test` stays radio-free by default.

use btleplug::api::{Central, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Manager, Peripheral};
use futures::StreamExt;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::protocol::{build_request, hex, unhex, CMD_FD, CMD_FE};

fn svc_uuid() -> Uuid {
    Uuid::from_u128(0x0000ae00_0000_1000_8000_00805f9b34fb)
}
fn wr_uuid() -> Uuid {
    Uuid::from_u128(0x0000ae01_0000_1000_8000_00805f9b34fb)
}
fn nt_uuid() -> Uuid {
    Uuid::from_u128(0x0000ae02_0000_1000_8000_00805f9b34fb)
}

/// A device seen during a BLE scan (the backend's "Bluetooth check").
#[derive(Debug, Clone)]
pub struct Discovered {
    pub id: String,
    pub name: Option<String>,
    pub address: String,
    pub rssi: Option<i16>,
    pub tx_power: Option<i16>,
    /// Service UUIDs advertised (identify the class of device).
    pub services: Vec<String>,
    /// Bluetooth SIG manufacturer company IDs from advertisement data.
    pub manufacturer_ids: Vec<u16>,
}

/// Scan for advertising BLE peripherals for `timeout` and return them (deduped by address).
pub async fn scan(timeout: Duration) -> Result<Vec<Discovered>, String> {
    let manager = Manager::new().await.map_err(|e| format!("btleplug manager: {e}"))?;
    let adapters = manager.adapters().await.map_err(|e| format!("adapters: {e}"))?;
    let adapter = adapters.into_iter().next().ok_or("no Bluetooth adapter")?;
    adapter.start_scan(ScanFilter::default()).await.map_err(|e| format!("scan: {e}"))?;

    let deadline = Instant::now() + timeout;
    let mut out: Vec<Discovered> = Vec::new();
    while Instant::now() < deadline {
        let peripherals = adapter.peripherals().await.unwrap_or_default();
        for p in peripherals {
            if let Ok(Some(props)) = p.properties().await {
                let address = props.address.to_string();
                let id = p.id().to_string();
                let services: Vec<String> = props.services.iter().map(|u| u.to_string()).collect();
                let manufacturer_ids: Vec<u16> = props.manufacturer_data.keys().copied().collect();
                if let Some(existing) = out.iter_mut().find(|d| d.id == id) {
                    if props.rssi.is_some() {
                        existing.rssi = props.rssi;
                    }
                    if props.local_name.is_some() {
                        existing.name = props.local_name.clone();
                    }
                    if props.tx_power_level.is_some() {
                        existing.tx_power = props.tx_power_level;
                    }
                    for s in services {
                        if !existing.services.contains(&s) {
                            existing.services.push(s);
                        }
                    }
                    for m in manufacturer_ids {
                        if !existing.manufacturer_ids.contains(&m) {
                            existing.manufacturer_ids.push(m);
                        }
                    }
                } else {
                    out.push(Discovered {
                        id,
                        name: props.local_name.clone(),
                        address,
                        rssi: props.rssi,
                        tx_power: props.tx_power_level,
                        services,
                        manufacturer_ids,
                    });
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let _ = adapter.stop_scan().await;
    Ok(out)
}

/// One command write + the `BB<cmd>` reply.
pub struct CommandReply {
    pub frame: String,
    pub reply: Option<String>,
}

pub struct BleLink {
    peripheral: Peripheral,
    write_char: btleplug::api::Characteristic,
    rx: mpsc::Receiver<String>,
}

impl BleLink {
    pub async fn connect_by_name(name: &str) -> Result<BleLink, String> {
        let manager = Manager::new().await.map_err(|e| format!("btleplug manager: {e}"))?;
        let adapters = manager.adapters().await.map_err(|e| format!("adapters: {e}"))?;
        let adapter = adapters.into_iter().next().ok_or("no Bluetooth adapter")?;

        adapter.start_scan(ScanFilter::default()).await.map_err(|e| format!("scan: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut found: Option<Peripheral> = None;
        while Instant::now() < deadline && found.is_none() {
            let peripherals = adapter.peripherals().await.unwrap_or_default();
            for p in peripherals {
                if let Ok(Some(props)) = p.properties().await {
                    if props.local_name.as_deref() == Some(name) {
                        found = Some(p);
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let _ = adapter.stop_scan().await;
        let peripheral = found.ok_or_else(|| format!("{name} not advertising"))?;

        peripheral.connect().await.map_err(|e| format!("connect: {e}"))?;
        peripheral.discover_services().await.map_err(|e| format!("discover: {e}"))?;
        let chars = peripheral.characteristics();

        let write_char = chars
            .iter()
            .find(|c| c.uuid == wr_uuid())
            .cloned()
            .ok_or("AE01 write characteristic missing")?;
        let notify_char = chars
            .iter()
            .find(|c| c.uuid == nt_uuid())
            .cloned()
            .ok_or("AE02 notify characteristic missing")?;
        let _ = svc_uuid();

        peripheral.subscribe(&notify_char).await.map_err(|e| format!("subscribe AE02: {e}"))?;
        let mut stream = peripheral
            .notifications()
            .await
            .map_err(|e| format!("notifications: {e}"))?;
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            while let Some(note) = stream.next().await {
                if note.uuid == nt_uuid() {
                    let _ = tx.send(hex(&note.value)).await;
                }
            }
        });

        Ok(BleLink { peripheral, write_char, rx })
    }

    pub async fn write(&self, cmd: u8, payload: &[u8]) -> Result<String, String> {
        let frame = build_request(cmd, payload);
        self.peripheral
            .write(&self.write_char, &frame, WriteType::WithoutResponse)
            .await
            .map_err(|e| format!("write AE01: {e}"))?;
        Ok(hex(&frame))
    }

    pub async fn write_hex(&self, cmd: u8, payload_hex: &str) -> Result<String, String> {
        let payload = unhex(payload_hex)?;
        self.write(cmd, &payload).await
    }

    /// Wait for the `BB<cmd>` reply that ACKs a write.
    pub async fn wait_reply(&mut self, cmd: u8, timeout: Duration) -> Option<String> {
        let prefix = format!("BB{:02X}", cmd);
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            match tokio::time::timeout(left, self.rx.recv()).await {
                Ok(Some(h)) if h.starts_with(&prefix) => return Some(h),
                Ok(Some(_)) => continue,
                _ => return None,
            }
        }
    }

    pub async fn disconnect(&self) {
        let _ = self.peripheral.disconnect().await;
    }
}

/// One `FD 01` arm + ack wait (re-used per pair attempt; the ack is a receipt, not proof of effect).
pub(crate) async fn arm_once(ble: &mut BleLink) -> Result<(String, Option<String>), String> {
    let sent = ble.write_hex(CMD_FD, "01").await?;
    let ack = ble.wait_reply(CMD_FD, Duration::from_secs(3)).await;
    Ok((sent, ack))
}

/// The measured session state, with the BLE link still held.
pub struct Setup {
    pub layers: crate::host::Layers,
    pub services: Option<String>,
    pub output: String,
    pub audio_bt: bool,
    pub log: Vec<String>,
    pub ble: BleLink,
}

impl Setup {
    /// Re-read every layer from the host (after a link event).
    pub fn refresh(&mut self, host: &dyn crate::host::Host, cfg: &crate::host::Config) {
        use crate::host::{attest, classify_profiles, classify_route, Layer};
        let connected = host.is_connected();
        let services = if connected { host.services() } else { None };
        self.services = services.clone();
        self.layers.classic = if connected { Layer::Present } else { Layer::Absent };
        self.layers.profiles = classify_profiles(connected, services.as_deref());
        self.output = host.current_output();
        self.audio_bt = host.audio_bt();
        self.layers.route = classify_route(&self.output, &cfg.classic_name, self.audio_bt);
        self.layers.attested = attest(&self.layers);
    }
}

/// Run the measured setup sequence and return a live session (BLE still held).
pub async fn start(host: &dyn crate::host::Host, cfg: &crate::host::Config) -> Result<Setup, String> {
    use crate::host::{attest, classify_profiles, classify_route, Layer, Layers};

    let mut log = Vec::new();
    let mut ble = BleLink::connect_by_name(&cfg.device_name).await?;
    log.push(format!("BLE connected to {}", cfg.device_name));

    let (sent, ack) = arm_once(&mut ble).await?;
    log.push(format!("TX {sent}"));
    let ack = ack.ok_or("no BBFD ack after FD 01")?;
    log.push(format!("RX {ack}"));

    if cfg.fresh_pair || !host.paired() {
        let mut paired = false;
        for attempt in 1..=4 {
            let _ = host.unpair();
            let (sent, ack) = arm_once(&mut ble).await?;
            log.push(format!("pair attempt {attempt}: TX {sent}, RX {}", ack.unwrap_or_else(|| "none".into())));
            match host.pair(&cfg.pin) {
                Ok(true) => {
                    paired = true;
                    log.push(format!("fresh pair PIN {} landed", cfg.pin));
                    break;
                }
                Ok(false) => log.push(format!("pair attempt {attempt} missed the window")),
                Err(e) => log.push(format!("pair attempt {attempt} error: {e}")),
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        if !paired {
            return Err("fresh pair never landed inside the window — do the physical MODE 7 s hold while this runs".into());
        }
    } else {
        log.push("bond retained — plain connect path".into());
    }

    let fe = ble.write_hex(CMD_FE, "01").await?;
    log.push(format!("TX {fe}"));
    if let Some(ack) = ble.wait_reply(CMD_FE, Duration::from_secs(3)).await {
        log.push(format!("RX {ack}"));
    }

    let connected = host.connect_nonblocking(cfg.connect_timeout)?;
    log.push(format!("classic connect: {}", if connected { "connected" } else { "refused" }));

    let mut services = None;
    if connected {
        let deadline = Instant::now() + cfg.profiles_timeout;
        while Instant::now() < deadline {
            services = host.services();
            if let Some(line) = &services {
                if line.to_uppercase().contains("A2DP") {
                    break;
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if let Some(line) = &services {
        log.push(format!("device profile set: {line}"));
    }

    if classify_profiles(connected, services.as_deref()) == Layer::Present {
        host.set_output(&cfg.classic_name)?;
        log.push(format!("OS output set to {}", cfg.classic_name));
    }

    let output = host.current_output();
    let audio_bt = host.audio_bt();
    let layers = Layers {
        ble: Layer::Present,
        classic: if connected { Layer::Present } else { Layer::Absent },
        profiles: classify_profiles(connected, services.as_deref()),
        route: classify_route(&output, &cfg.classic_name, audio_bt),
        attested: Layer::Unknown,
    };
    let mut setup = Setup { layers, services, output, audio_bt, log, ble };
    setup.layers.attested = attest(&setup.layers);
    Ok(setup)
}
