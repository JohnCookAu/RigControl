//! AMD Ryzen (Zen 2–5) temperatures via SMN registers, using the `AMDFamily17` PawnIO
//! module (supports CPU families 17h–1Ah; Ryzen 9000 is family 1Ah).
//! Formulas from LibreHardwareMonitor's `Amd17Cpu.cs`.

use crate::mutex::{NamedMutex, PCI_BUS};
use crate::pawnio::Module;
use crate::Result;

static BLOB: &[u8] = include_bytes!("../modules/AMDFamily17.bin");

const THM_TCON_CUR_TMP: u64 = 0x0005_9800;
/// Desktop Zen 4/Zen 5 (Raphael, Granite Ridge) CCD temperature registers.
const CCD1_TEMP: u64 = 0x0005_9B08;
const MAX_CCDS: u64 = 8;

pub struct AmdCpu {
    m: Module,
    pci: NamedMutex,
}

#[derive(Debug, Clone)]
pub struct CpuTemps {
    /// Tctl/Tdie: the value fan curves should follow.
    pub tctl: f32,
    pub ccds: Vec<f32>,
}

impl AmdCpu {
    pub fn open() -> Result<Self> {
        Ok(Self { m: Module::load("AMDFamily17", BLOB)?, pci: NamedMutex::open(PCI_BUS)? })
    }

    fn read_smn(&self, addr: u64) -> Result<u32> {
        let _g = self.pci.lock(500)?;
        Ok(self.m.execute("ioctl_read_smn", &[addr], 1)?.first().copied().unwrap_or(0) as u32)
    }

    pub fn temps(&self) -> Result<CpuTemps> {
        let tctl = decode_tctl(self.read_smn(THM_TCON_CUR_TMP)?);
        let mut ccds = Vec::new();
        for i in 0..MAX_CCDS {
            let raw = self.read_smn(CCD1_TEMP + i * 4)?;
            if let Some(t) = decode_ccd(raw) {
                ccds.push(t);
            }
        }
        Ok(CpuTemps { tctl, ccds })
    }
}

pub fn decode_tctl(raw: u32) -> f32 {
    let t = (raw >> 21) as f32 * 0.125;
    let offset_range = raw & 0x8_0000 != 0 || raw & 0x3_0000 == 0x3_0000;
    if offset_range {
        t - 49.0
    } else {
        t
    }
}

pub fn decode_ccd(raw: u32) -> Option<f32> {
    let v = raw & 0xFFF;
    if v == 0 {
        return None;
    }
    let t = v as f32 * 0.125 - 305.0;
    (t < 125.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tctl_plain_and_offset() {
        assert_eq!(decode_tctl(497 << 21), 62.125);
        assert_eq!(decode_tctl((889 << 21) | 0x8_0000), 62.125);
    }

    #[test]
    fn ccd_decode() {
        assert_eq!(decode_ccd(0), None);
        assert_eq!(decode_ccd(2903), Some(57.875));
    }
}
