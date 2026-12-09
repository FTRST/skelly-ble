//! Pure protocol core for the SVI Animated Skelly control channel.
//!
//! Everything here is data manipulation: the `AA` request frame, the `BB` reply frame, the CRC8
//! rule, the command bytes, and the servo action mask. No socket, no radio, no permissions — it
//! unit-tests against the captured frames in `animated-skelly-ble/evidence`.
//!
//! Normative source: `animated-skelly-ble/docs/PROTOCOL.md` §3 (frame format + CRC).

/// Request header.
pub const REQ_HEADER: u8 = 0xAA;
/// Reply header.
pub const RSP_HEADER: u8 = 0xBB;

pub const CMD_CA: u8 = 0xCA; // set music-play animation = servo action bitmask
pub const CMD_C6: u8 = 0xC6; // play stored file / global stop
pub const CMD_D0: u8 = 0xD0; // file list
pub const CMD_E0: u8 = 0xE0; // device info
pub const CMD_E1: u8 = 0xE1; // live-mode parameters (action mask + channels + eye)
pub const CMD_E5: u8 = 0xE5; // volume read
pub const CMD_E6: u8 = 0xE6; // classic name (the sole reply with no CRC)
pub const CMD_FA: u8 = 0xFA; // set volume 0-100
pub const CMD_FD: u8 = 0xFD; // arm classic radio
pub const CMD_FE: u8 = 0xFE; // audio source select

/// CRC8: poly `0x8C` reflected, init `0x00`, no xorout, LSB-first.
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0x8C } else { crc >> 1 };
        }
    }
    crc
}

/// Build a request: `AA` + cmd + payload zero-padded to 8 bytes + CRC over everything before it.
pub fn build_request(cmd: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![REQ_HEADER, cmd];
    let mut p = payload.to_vec();
    if p.len() < 8 {
        p.resize(8, 0);
    }
    body.extend_from_slice(&p);
    let crc = crc8(&body);
    body.push(crc);
    body
}

/// Build a frame from a payload hex string (`"01"` → `FD 01` style).
pub fn build_hex(cmd: u8, payload_hex: &str) -> Result<Vec<u8>, String> {
    let payload = unhex(payload_hex)?;
    Ok(build_request(cmd, &payload))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub cmd: u8,
    pub payload: Vec<u8>,
    /// `None` for `BBE6` (the sole reply with no CRC).
    pub crc_ok: Option<bool>,
}

/// Parse a reply. `BBE6` carries no CRC, so its whole tail is payload.
pub fn parse_reply(frame: &[u8]) -> Option<Reply> {
    if frame.len() < 3 || frame[0] != RSP_HEADER {
        return None;
    }
    let cmd = frame[1];
    if cmd == CMD_E6 {
        return Some(Reply { cmd, payload: frame[2..].to_vec(), crc_ok: None });
    }
    let tail = *frame.last().unwrap();
    let body = &frame[..frame.len() - 1];
    Some(Reply { cmd, payload: frame[2..frame.len() - 1].to_vec(), crc_ok: Some(crc8(body) == tail) })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02X}", b)).collect()
}

pub fn unhex(s: &str) -> Result<Vec<u8>, String> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    if clean.len() % 2 != 0 {
        return Err(format!("odd-length hex string: {clean}"));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let pair = &clean[i..i + 2];
        out.push(u8::from_str_radix(pair, 16).map_err(|e| format!("bad hex '{pair}': {e}"))?);
    }
    Ok(out)
}

/// A movable body group. The box has no per-servo angle command — the mask selects which groups
/// perform the stored choreography.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Head,
    Arm,
    Torso,
}

impl Part {
    /// The `CA` bit for this group.
    pub fn bit(self) -> u8 {
        match self {
            Part::Head => 0x01,
            Part::Arm => 0x02,
            Part::Torso => 0x04,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Part::Head => "head",
            Part::Arm => "arm",
            Part::Torso => "torso/waist",
        }
    }
}

/// A servo action bitmask for the `CA` command. `07` = all three, `FF` = every part, `00` = none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mask(pub u8);

impl Mask {
    pub const NONE: Mask = Mask(0x00);
    pub const HEAD: Mask = Mask(0x01);
    pub const ARM: Mask = Mask(0x02);
    pub const TORSO: Mask = Mask(0x04);
    pub const ALL: Mask = Mask(0x07);
    pub const EVERY_PART: Mask = Mask(0xFF);

    /// Combine parts into one mask (OR of their bits).
    pub fn of(parts: &[Part]) -> Mask {
        Mask(parts.iter().fold(0u8, |acc, p| acc | p.bit()))
    }

    pub fn bits(self) -> u8 {
        self.0
    }

    /// Human label for the set bits (`"01"` → `"head"`, `"07"` → `"head+arm+torso/waist"`).
    pub fn label(self) -> String {
        if self.0 == 0 {
            return "none".to_string();
        }
        let mut names = Vec::new();
        for part in [Part::Head, Part::Arm, Part::Torso] {
            if self.0 & part.bit() != 0 {
                names.push(part.label());
            }
        }
        if names.is_empty() {
            format!("0x{:02X}", self.0)
        } else {
            names.join("+")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_documented_arm_frame() {
        assert_eq!(hex(&build_request(CMD_FD, &[0x01])), "AAFD0100000000000000D1");
    }

    #[test]
    fn builds_the_documented_source_frame() {
        assert_eq!(hex(&build_request(CMD_FE, &[0x01])), "AAFE010000000000000024");
    }

    #[test]
    fn builds_the_documented_info_query() {
        assert_eq!(hex(&build_request(CMD_E0, &[])), "AAE0000000000000000073");
    }

    #[test]
    fn pads_short_payloads_to_eight_bytes() {
        let f = build_request(CMD_FA, &[0x64]);
        assert_eq!(f.len(), 11);
        assert_eq!(&f[2..10], &[0x64, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn parses_a_crc_valid_reply() {
        let r = parse_reply(&unhex("BBFD01000000000000000039").unwrap()).unwrap();
        assert_eq!(r.cmd, CMD_FD);
        assert_eq!(r.crc_ok, Some(true));
        assert_eq!(r.payload.len(), 9);
    }

    #[test]
    fn parses_a_bad_crc_as_false_not_none() {
        let r = parse_reply(&unhex("BBFD01000000000000000038").unwrap()).unwrap();
        assert_eq!(r.crc_ok, Some(false));
    }

    #[test]
    fn parses_bbe6_without_a_crc() {
        let h = "BBE615416E696D6174656420536B656C6C79284C697665290000000000000000";
        let r = parse_reply(&unhex(h).unwrap()).unwrap();
        assert_eq!(r.cmd, CMD_E6);
        assert_eq!(r.crc_ok, None);
        assert_eq!(r.payload.len(), 30);
    }

    #[test]
    fn rejects_a_non_reply_header() {
        assert!(parse_reply(&unhex("AAFD0100").unwrap()).is_none());
    }

    #[test]
    fn crc_round_trips_known_frames() {
        assert_eq!(crc8(&unhex("AAFD0100000000000000").unwrap()), 0xD1);
        assert_eq!(crc8(&unhex("AAFE0100000000000000").unwrap()), 0x24);
        assert_eq!(crc8(&unhex("BBFD010000000000000000").unwrap()), 0x39);
        assert_eq!(crc8(&unhex("BBFE010000000000000000").unwrap()), 0x72);
    }

    #[test]
    fn builds_the_movement_action_frames() {
        assert_eq!(hex(&build_request(CMD_CA, &[0x01])), "AACA010000000000000051"); // head
        assert_eq!(hex(&build_request(CMD_CA, &[0x02])), "AACA020000000000000094"); // arm
        assert_eq!(hex(&build_request(CMD_CA, &[0x04])), "AACA040000000000000007"); // torso
        assert_eq!(hex(&build_request(CMD_CA, &[0x07])), "AACA0700000000000000C2"); // all three
        assert_eq!(hex(&build_request(CMD_CA, &[0xFF])), "AACAFF00000000000000CF"); // every part
    }

    #[test]
    fn part_bits_match_the_hardware_confirmed_masks() {
        assert_eq!(Part::Head.bit(), 0x01);
        assert_eq!(Part::Arm.bit(), 0x02);
        assert_eq!(Part::Torso.bit(), 0x04);
        assert_eq!(Mask::of(&[Part::Head]).bits(), 0x01);
        assert_eq!(Mask::of(&[Part::Arm, Part::Torso]).bits(), 0x06);
        assert_eq!(Mask::of(&[Part::Head, Part::Arm, Part::Torso]).bits(), 0x07);
        assert_eq!(Mask::ALL.bits(), 0x07);
    }

    #[test]
    fn mask_labels_name_the_bits() {
        assert_eq!(Mask::NONE.label(), "none");
        assert_eq!(Mask::HEAD.label(), "head");
        assert_eq!(Mask::ALL.label(), "head+arm+torso/waist");
        assert_eq!(Mask(0x08).label(), "0x08");
    }
}
