//! Nuvoton NCT6799D Super I/O: 7 fan inputs/outputs plus temperatures.
//!
//! Register map from LibreHardwareMonitor's `Nct677X.cs` (NCT6797D/98D/99D family)
//! and the Linux `nct6775` driver.
//!
//! Safety: writing a fan's duty first saves that output's original mode and duty.
//! `release` and `Drop` write them back, which returns the fan to the BIOS's own curve.

use crate::lpc::LpcIo;
use crate::mutex::{NamedMutex, ISA_BUS};
use crate::{HwError, Result};
use std::time::Duration;

pub const CHIP_ID: u16 = 0xD802;
const HWM_LDN: u8 = 0x0B;
const BANK_SELECT: u8 = 0x4E;
pub const FAN_COUNT: usize = 7;

const FAN_COUNT_REG: [u16; FAN_COUNT] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
const FAN_PWM_OUT_REG: [u16; FAN_COUNT] = [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];
const FAN_PWM_COMMAND_REG: [u16; FAN_COUNT] = [0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09];
const FAN_CONTROL_MODE_REG: [u16; FAN_COUNT] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];

/// (label, value register, half-degree register, half bit, source-select register)
const TEMPS: [(&str, u16, u16, u8, u16); 9] = [
    ("PECI_0", 0x073, 0x074, 7, 0x100),
    ("CPUTIN", 0x075, 0x076, 7, 0x200),
    ("SYSTIN", 0x077, 0x078, 7, 0x300),
    ("AUXTIN0", 0x079, 0x07A, 7, 0x800),
    ("AUXTIN1", 0x07B, 0x07C, 7, 0x900),
    ("AUXTIN2", 0x07D, 0x07E, 7, 0xA00),
    ("AUXTIN3", 0x4A0, 0x49E, 6, 0xB00),
    ("TSENSOR", 0x4A2, 0x4A1, 7, 0xC00),
    ("SMBUSMASTER0", 0x150, 0x151, 7, 0x622),
];

#[derive(Debug, Clone)]
pub struct Temp {
    pub label: &'static str,
    /// Source-select value: which physical input feeds this monitor slot.
    pub source: u8,
    pub celsius: f32,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    /// RPM per fan input; `None` = nothing connected / no tach signal.
    pub fan_rpm: [Option<f32>; FAN_COUNT],
    /// Current output duty per fan, 0–100 %.
    pub fan_duty: [f32; FAN_COUNT],
    /// Raw control-mode register per fan (0 = manual).
    pub fan_mode: [u8; FAN_COUNT],
    pub temps: Vec<Temp>,
}

pub struct Nct6799 {
    lpc: LpcIo,
    isa: NamedMutex,
    pub slot: u8,
    pub base: u16,
    /// Original (mode, duty command) per output, saved before our first write.
    saved: [Option<(u8, u8)>; FAN_COUNT],
}

const LOCK_MS: u32 = 500;

impl Nct6799 {
    /// Find the chip on either Super I/O slot. Reads config registers, clears the
    /// chip's hardware-monitor I/O lock bit (as LibreHardwareMonitor does), and
    /// whitelists the monitor's I/O range with PawnIO.
    pub fn detect() -> Result<Self> {
        let mut lpc = LpcIo::open()?;
        let isa = NamedMutex::open(ISA_BUS)?;
        let mut seen = Vec::new();
        for slot in 0..2u8 {
            lpc.select_slot(slot)?;
            let guard = isa.lock(LOCK_MS)?;
            lpc.enter()?;
            let id = lpc.sio_inw(0x20)?;
            if id != CHIP_ID {
                seen.push(format!("slot {slot} (port {:#x}): chip id {id:#06x}", lpc.reg_port()));
                lpc.exit()?;
                continue;
            }
            // Hardware-monitor I/O space lock (bit 4 of 0x28).
            let opt = lpc.sio_inb(0x28)?;
            if opt & 0x10 != 0 {
                lpc.sio_outb(0x28, opt & !0x10)?;
            }
            lpc.find_bars()?;
            lpc.sio_outb(0x07, HWM_LDN)?;
            let base = lpc.sio_inw(0x60)?;
            std::thread::sleep(Duration::from_millis(1));
            let verify = lpc.sio_inw(0x60)?;
            lpc.exit()?;
            drop(guard);
            let base = if base & 0x07 == 0x05 { base & 0xFFF8 } else { base };
            if base != verify & 0xFFF8 && base != verify {
                return Err(HwError::NotFound(format!("NCT6799D base address unstable ({base:#x} vs {verify:#x})")));
            }
            if base < 0x100 || base & 0xF007 != 0 {
                return Err(HwError::NotFound(format!("NCT6799D reported an invalid base address {base:#x}")));
            }
            return Ok(Self { lpc, isa, slot, base, saved: [None; FAN_COUNT] });
        }
        Err(HwError::NotFound(format!("no NCT6799D found ({})", seen.join("; "))))
    }

    fn read(&self, reg: u16) -> Result<u8> {
        let (idx, data) = (self.base + 5, self.base + 6);
        self.lpc.outb(idx, BANK_SELECT)?;
        self.lpc.outb(data, (reg >> 8) as u8)?;
        self.lpc.outb(idx, reg as u8)?;
        self.lpc.inb(data)
    }

    fn write(&self, reg: u16, value: u8) -> Result<()> {
        let (idx, data) = (self.base + 5, self.base + 6);
        self.lpc.outb(idx, BANK_SELECT)?;
        self.lpc.outb(data, (reg >> 8) as u8)?;
        self.lpc.outb(idx, reg as u8)?;
        self.lpc.outb(data, value)
    }

    /// Read every fan and temperature. Read-only.
    pub fn snapshot(&self) -> Result<Snapshot> {
        let _g = self.isa.lock(LOCK_MS)?;
        let mut fan_rpm = [None; FAN_COUNT];
        let mut fan_duty = [0.0; FAN_COUNT];
        let mut fan_mode = [0u8; FAN_COUNT];
        for i in 0..FAN_COUNT {
            let hi = self.read(FAN_COUNT_REG[i])? as u32;
            let lo = self.read(FAN_COUNT_REG[i] + 1)? as u32;
            fan_rpm[i] = rpm_from_count((hi << 5) | (lo & 0x1F));
            fan_duty[i] = self.read(FAN_PWM_OUT_REG[i])? as f32 / 2.55;
            fan_mode[i] = self.read(FAN_CONTROL_MODE_REG[i])?;
        }
        let mut temps: Vec<Temp> = Vec::new();
        for (label, reg, half, bit, src) in TEMPS {
            let source = self.read(src)? & 0x1F;
            // 0 = slot unused; 31 = input not connected (reads a bogus 100 °C).
            // Several monitor slots can watch the same input: keep the first.
            if source == 0 || source == 31 || temps.iter().any(|t| t.source == source) {
                continue;
            }
            let v = self.read(reg)?;
            let h = self.read(half)?;
            if let Some(celsius) = decode_temp(v, h, bit) {
                temps.push(Temp { label, source, celsius });
            }
        }
        Ok(Snapshot { fan_rpm, fan_duty, fan_mode, temps })
    }

    /// Take manual control of one fan output and set its duty (0–100 %).
    /// The first call for an output saves its original settings for `release`.
    pub fn set_duty(&mut self, fan: usize, percent: f32) -> Result<()> {
        assert!(fan < FAN_COUNT);
        let _g = self.isa.lock(LOCK_MS)?;
        if self.saved[fan].is_none() {
            let mode = self.read(FAN_CONTROL_MODE_REG[fan])?;
            let cmd = self.read(FAN_PWM_COMMAND_REG[fan])?;
            self.saved[fan] = Some((mode, cmd));
        }
        self.write(FAN_CONTROL_MODE_REG[fan], 0)?;
        self.write(FAN_PWM_COMMAND_REG[fan], duty_to_raw(percent))
    }

    /// Give one fan back to the BIOS (restore its saved mode and duty).
    pub fn release(&mut self, fan: usize) -> Result<()> {
        if let Some((mode, cmd)) = self.saved[fan] {
            let _g = self.isa.lock(LOCK_MS)?;
            self.write(FAN_CONTROL_MODE_REG[fan], mode)?;
            self.write(FAN_PWM_COMMAND_REG[fan], cmd)?;
            self.saved[fan] = None;
        }
        Ok(())
    }

    pub fn release_all(&mut self) {
        for i in 0..FAN_COUNT {
            // Best effort: keep going so one failure can't strand the other fans.
            let _ = self.release(i);
        }
    }

    pub fn is_controlling(&self, fan: usize) -> bool {
        self.saved[fan].is_some()
    }

    /// The BIOS settings saved for each output we control, as (mode, duty command).
    /// The service writes these to disk so a crash can't strand a fan in manual mode.
    pub fn saved_state(&self) -> [Option<(u8, u8)>; FAN_COUNT] {
        self.saved
    }

    /// Take over BIOS settings saved by an earlier run that didn't exit cleanly, so
    /// `release` puts them back. Only fills outputs we haven't saved ourselves.
    pub fn adopt_saved(&mut self, fan: usize, mode: u8, cmd: u8) {
        if fan < FAN_COUNT && self.saved[fan].is_none() {
            self.saved[fan] = Some((mode, cmd));
        }
    }
}

impl Drop for Nct6799 {
    fn drop(&mut self) {
        self.release_all();
    }
}

/// 13-bit fan count to RPM. `None` below the chip's minimum count (bogus);
/// a saturated count means the fan isn't turning.
pub fn rpm_from_count(count: u32) -> Option<f32> {
    if count >= 0x1FFF {
        Some(0.0)
    } else if count >= 0x15 {
        Some(1_350_000.0 / count as f32)
    } else {
        None
    }
}

pub fn decode_temp(value: u8, half: u8, half_bit: u8) -> Option<f32> {
    let doubled = ((value as i8 as i32) << 1) | ((half >> half_bit) & 1) as i32;
    let c = doubled as f32 * 0.5;
    (-55.0..=125.0).contains(&c).then_some(c)
}

pub fn duty_to_raw(percent: f32) -> u8 {
    (percent.clamp(0.0, 100.0) * 2.55).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpm_conversion() {
        assert_eq!(rpm_from_count(0x1FFF), Some(0.0));
        assert_eq!(rpm_from_count(0x10), None);
        let r = rpm_from_count(1082).unwrap();
        assert!((r - 1247.7).abs() < 0.1, "{r}");
    }

    #[test]
    fn temp_decoding() {
        assert_eq!(decode_temp(37, 0x00, 7), Some(37.0));
        assert_eq!(decode_temp(37, 0x80, 7), Some(37.5));
        assert_eq!(decode_temp(0xF6, 0x00, 7), Some(-10.0));
        assert_eq!(decode_temp(127, 0x80, 7), None);
    }

    #[test]
    fn duty_mapping() {
        assert_eq!(duty_to_raw(0.0), 0);
        assert_eq!(duty_to_raw(100.0), 255);
        assert_eq!(duty_to_raw(54.0), 138);
        assert_eq!(duty_to_raw(150.0), 255);
    }
}
