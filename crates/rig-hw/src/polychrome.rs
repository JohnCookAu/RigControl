//! ASRock Polychrome USB light controller (USB 26CE:01A2), driven directly over HID.
//! Protocol facts from OpenRGB's ASRockPolychromeUSB controller documentation/source;
//! this is an independent implementation.
//!
//! Every command is a 65-byte output report (report ID 0) and is answered by a 64-byte
//! input report. Colours go on the wire as G, R, B. The flash "commit" command (0x12) is
//! never sent.

use crate::hid::{self, HidDevice};
use crate::{HwError, Result};

pub const VID: u16 = 0x26CE;
pub const PID: u16 = 0x01A2;

const CMD_SET_ZONE: u8 = 0x10;
const CMD_READ_ZONE: u8 = 0x11;
const CMD_READ_HEADER: u8 = 0x14;
const CMD_WRITE_HEADER: u8 = 0x15;
const CFG_PRESENT: u8 = 0x01;
const CFG_LED_COUNT: u8 = 0x02;
const CFG_RG_SWAP: u8 = 0x03;
const ABSENT: u8 = 0x1E;
const DIRECT_FIRST: u8 = 0xE3;
const DIRECT_NEXT: u8 = 0xE4;
pub const ADDRESSABLE_MAX: usize = 100;

pub const ZONE_NAMES: [&str; 8] = ["RGB_LED1", "RGB_LED2", "ADDR_LED1", "ADDR_LED2", "PCH", "IO", "PCB", "ADDR_LED3"];

pub fn is_addressable(zone: u8) -> bool {
    matches!(zone, 2 | 3 | 7)
}

/// Built-in effects the controller runs by itself (no work for the PC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HwMode {
    Off = 0x00,
    Static = 0x01,
    Breathing = 0x02,
    Strobe = 0x03,
    Spectrum = 0x04,
    Random = 0x05,
    Wave = 0x07,
    Rainbow = 0x0E,
    /// Colours streamed from the PC, one frame at a time.
    Direct = 0x0F,
}

#[derive(Debug, Clone)]
pub struct Zone {
    pub index: u8,
    pub name: &'static str,
    pub leds: usize,
    pub mode: u8,
    pub color: [u8; 3],
    pub speed: u8,
}

pub struct Polychrome {
    dev: HidDevice,
    pub zones: Vec<Zone>,
    counts: [u8; 8],
    /// Zones already switched to direct mode (bit per zone index).
    direct_zones: u8,
    /// Reused frame buffer, so streaming doesn't allocate.
    buf: Vec<u8>,
    /// Send the whole stream every frame (as OpenRGB does). When false, stop after the
    /// packet holding the last lit LED.
    pub full_frames: bool,
    /// Send all packets of a frame back-to-back and read the acknowledgements afterwards.
    pub pipeline: bool,
}

impl Polychrome {
    pub fn open() -> Result<Self> {
        let path = hid::find(VID, PID).into_iter().next().ok_or_else(|| HwError::NotFound("ASRock light controller not found".into()))?;
        let dev = HidDevice::open(&path)?;
        let mut p = Polychrome { dev, zones: vec![], counts: [ABSENT; 8], direct_zones: 0, buf: Vec::with_capacity(1024), full_frames: true, pipeline: false };
        p.discover()?;
        Ok(p)
    }

    fn cmd(&self, bytes: &[(usize, u8)]) -> Result<[u8; 65]> {
        let mut b = [0u8; 65];
        for &(i, v) in bytes {
            b[i] = v;
        }
        self.dev.write(&b)?;
        let mut r = [0u8; 65];
        self.dev.read(&mut r, 500)?;
        Ok(r)
    }

    fn discover(&mut self) -> Result<()> {
        let counts = self.cmd(&[(1, CMD_READ_HEADER), (3, CFG_LED_COUNT)])?;
        // Replies arrive with the report ID in byte 0, so payloads sit one byte later
        // than in hidapi-based descriptions: [4] echoes the query, data starts at [5].
        let present = self.cmd(&[(1, CMD_READ_HEADER), (3, CFG_PRESENT)])?[5];
        self.counts.copy_from_slice(&counts[5..13]);
        self.zones.clear();
        for z in 0..8u8 {
            let n = self.counts[z as usize];
            if n == ABSENT || present & (1 << z) == 0 {
                continue;
            }
            let st = self.cmd(&[(1, CMD_READ_ZONE), (3, z)])?;
            self.zones.push(Zone {
                index: z,
                name: ZONE_NAMES[z as usize],
                leds: n as usize,
                mode: st[5],
                color: [st[7], st[6], st[8]],
                speed: st[9],
            });
        }
        Ok(())
    }

    /// Raw replies to the three read-only header queries (for diagnosis).
    pub fn raw_headers(&self) -> Result<Vec<(u8, [u8; 65])>> {
        let mut v = Vec::new();
        for cfg in [CFG_PRESENT, CFG_LED_COUNT, CFG_RG_SWAP] {
            v.push((cfg, self.cmd(&[(1, CMD_READ_HEADER), (3, cfg)])?));
        }
        for z in 0..8u8 {
            v.push((0x80 | z, self.cmd(&[(1, CMD_READ_ZONE), (3, z)])?));
        }
        Ok(v)
    }

    pub fn zone(&self, name: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.name.eq_ignore_ascii_case(name))
    }

    fn set_rg_swap_off(&self) -> Result<()> {
        self.set_rg_swap(0)
    }

    /// Current red/green swap mask (bit per zone index).
    pub fn rg_swap(&self) -> Result<u8> {
        Ok(self.cmd(&[(1, CMD_READ_HEADER), (3, CFG_RG_SWAP)])?[5])
    }

    pub fn set_rg_swap(&self, mask: u8) -> Result<()> {
        self.cmd(&[(1, CMD_WRITE_HEADER), (3, CFG_RG_SWAP), (4, mask)]).map(|_| ())
    }

    /// Run a built-in effect on one zone. `speed`: 0 = fastest, 255 = slowest.
    pub fn set_mode(&mut self, zone: u8, mode: HwMode, rgb: [u8; 3], speed: u8) -> Result<()> {
        self.set_rg_swap_off()?;
        self.cmd(&[(1, CMD_SET_ZONE), (3, zone), (4, mode as u8), (5, rgb[1]), (6, rgb[0]), (7, rgb[2]), (8, speed), (9, 0xFF)])?;
        if mode != HwMode::Direct {
            self.direct_zones &= !(1 << zone);
        }
        Ok(())
    }

    /// Change the LED count the controller assumes for an addressable header.
    pub fn set_led_count(&mut self, zone: u8, leds: usize) -> Result<()> {
        if !is_addressable(zone) {
            return Err(HwError::NotFound("only addressable headers have a settable LED count".into()));
        }
        let mut c = self.counts;
        c[zone as usize] = leds.min(ADDRESSABLE_MAX) as u8;
        let mut bytes = vec![(1, CMD_WRITE_HEADER), (3, CFG_LED_COUNT)];
        bytes.extend(c.iter().enumerate().map(|(i, &v)| (4 + i, v)));
        self.cmd(&bytes)?;
        self.discover()
    }

    /// Put `zone` into direct mode (once), then send one frame. `frame` holds RGB per LED
    /// of that zone; other zones are sent black.
    pub fn show(&mut self, zone: u8, frame: &[[u8; 3]]) -> Result<()> {
        self.show_many(&[(zone, frame)])
    }

    /// Stream one frame to several zones at once (one USB stream covers every zone).
    pub fn show_many(&mut self, frames: &[(u8, &[[u8; 3]])]) -> Result<()> {
        // The board only plays the stream when every present zone is in direct mode
        // (as OpenRGB does it); zones without a frame are sent black.
        let all: Vec<u8> = self.zones.iter().map(|z| z.index).collect();
        for zone in all {
            if self.direct_zones & (1 << zone) == 0 {
                self.set_mode(zone, HwMode::Direct, [0, 0, 0], 0)?;
                self.direct_zones |= 1 << zone;
            }
        }
        // Stream layout: each present zone's LEDs (its configured count) back to back,
        // then zero padding up to the sum of the zones' maximums plus 8 LEDs.
        let data = &mut self.buf;
        data.clear();
        let mut max_total = 0usize;
        let mut last = 0usize;
        for z in &self.zones {
            max_total += if is_addressable(z.index) { ADDRESSABLE_MAX } else { z.leds };
            let start = data.len();
            if let Some((_, frame)) = frames.iter().find(|(i, _)| *i == z.index) {
                for c in frame.iter().take(z.leds) {
                    data.extend_from_slice(&[c[1], c[0], c[2]]);
                }
            }
            data.resize(start + z.leds * 3, 0);
            last = data.len() / 3;
        }
        data.resize((max_total + 8) * 3, 0);
        let data = std::mem::take(&mut self.buf);
        let r = self.send_stream(&data, last);
        self.buf = data;
        r
    }

    fn send_stream(&self, data: &[u8], last: usize) -> Result<()> {
        // With `full_frames` off, only as many packets as reach the last lit LED.
        let mut sent = 0usize;
        let mut first = true;
        let mut pending = 0u32;
        while sent < data.len() {
            let mut b = [0u8; 65];
            b[1] = CMD_SET_ZONE;
            b[3] = 0xFF;
            b[64] = 0x65;
            let (at, n) = if first { (9, 18) } else { (5, 19) };
            b[4] = if first { DIRECT_FIRST } else { DIRECT_NEXT };
            if first {
                b[7] = 0xFF;
            }
            let take = (n * 3).min(data.len() - sent);
            b[at..at + take].copy_from_slice(&data[sent..sent + take]);
            self.dev.write(&b)?;
            if self.pipeline {
                pending += 1;
            } else {
                let mut r = [0u8; 65];
                self.dev.read(&mut r, 200)?;
            }
            sent += take;
            first = false;
            if sent / 3 >= last && !self.full_frames {
                break;
            }
        }
        // Collect the acknowledgements after the whole frame has gone out.
        for _ in 0..pending {
            let mut r = [0u8; 65];
            self.dev.read(&mut r, 200)?;
        }
        Ok(())
    }
}
