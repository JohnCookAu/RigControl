//! AMD Radeon temperatures through AMD's Display Library (ADL, `atiadlxx.dll`), which is
//! installed with the Radeon driver. Uses the PMLog sensor snapshot
//! (`ADL2_New_QueryPMLogData_Get`), the same source LibreHardwareMonitor uses.
//! No administrator rights needed.

use crate::{HwError, Result};
use libloading::Library;
use std::ffi::{c_char, c_int, c_void};

const ADL_OK: c_int = 0;
const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_MAX_SENSORS: usize = 256;
const AMD_VENDOR: u32 = 0x1002;

// PMLog sensor indices (ADL_PMLOG_SENSORS).
const TEMP_EDGE: usize = 8;
const TEMP_MEM: usize = 9;
const FAN_RPM: usize = 14;
const TEMP_HOTSPOT: usize = 27;
const TEMP_GFX: usize = 28;

#[repr(C)]
struct AdapterInfo {
    size: c_int,
    adapter_index: c_int,
    udid: [c_char; ADL_MAX_PATH],
    bus: c_int,
    device: c_int,
    function: c_int,
    vendor_id: c_int,
    adapter_name: [c_char; ADL_MAX_PATH],
    display_name: [c_char; ADL_MAX_PATH],
    present: c_int,
    exist: c_int,
    driver_path: [c_char; ADL_MAX_PATH],
    driver_path_ext: [c_char; ADL_MAX_PATH],
    pnp_string: [c_char; ADL_MAX_PATH],
    os_display_index: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SensorData {
    supported: c_int,
    value: c_int,
}

#[repr(C)]
struct PmLogDataOutput {
    size: c_int,
    sensors: [SensorData; ADL_PMLOG_MAX_SENSORS],
}

type Ctx = *mut c_void;
type MallocCb = unsafe extern "system" fn(c_int) -> *mut c_void;
type FnCreate = unsafe extern "C" fn(MallocCb, c_int, *mut Ctx) -> c_int;
type FnDestroy = unsafe extern "C" fn(Ctx) -> c_int;
type FnCount = unsafe extern "C" fn(Ctx, *mut c_int) -> c_int;
type FnInfo = unsafe extern "C" fn(Ctx, *mut AdapterInfo, c_int) -> c_int;
type FnPmLog = unsafe extern "C" fn(Ctx, c_int, *mut PmLogDataOutput) -> c_int;
type FnI2c = unsafe extern "C" fn(Ctx, c_int, *mut AdlI2c) -> c_int;

/// ADLI2C: one transfer on a graphics card's I2C line.
#[repr(C)]
struct AdlI2c {
    size: c_int,
    line: c_int,
    address: c_int,
    offset: c_int,
    action: c_int,
    speed: c_int,
    data_size: c_int,
    data: *mut c_char,
}

const I2C_LINE_OEM: c_int = 1;
const I2C_ACTION_READ: c_int = 1;
const I2C_ACTION_WRITE: c_int = 2;

extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}

unsafe extern "system" fn adl_malloc(size: c_int) -> *mut c_void {
    malloc(size.max(0) as usize)
}

#[derive(Debug, Clone)]
pub struct GpuInfo {
    pub name: String,
    pub adapter_index: i32,
    pub bus: i32,
    /// PnP id, e.g. "PCI_VEN_1002&DEV_7590&SUBSYS_493E1DA2&…".
    pub udid: String,
}

impl GpuInfo {
    /// (device, subsystem vendor, subsystem device) parsed from the PnP id.
    pub fn pci_ids(&self) -> Option<(u16, u16, u16)> {
        let hex = |key: &str, len: usize| -> Option<u32> {
            let i = self.udid.find(key)? + key.len();
            u32::from_str_radix(self.udid.get(i..i + len)?, 16).ok()
        };
        let dev = hex("DEV_", 4)? as u16;
        let sub = hex("SUBSYS_", 8)?;
        Some((dev, sub as u16, (sub >> 16) as u16))
    }
}

#[derive(Debug, Clone, Default)]
pub struct GpuTemps {
    /// "GPU Core" (edge, or GFX if edge isn't reported).
    pub core: Option<f32>,
    pub hotspot: Option<f32>,
    pub memory: Option<f32>,
    pub fan_rpm: Option<f32>,
}

impl GpuTemps {
    /// What fan curves should follow: hot spot if reported, else core.
    pub fn for_curves(&self) -> Option<f32> {
        self.hotspot.or(self.core)
    }
}

pub struct AmdGpu {
    lib: Library,
    ctx: Ctx,
    pub info: GpuInfo,
}

unsafe impl Send for AmdGpu {}

fn cstr(b: &[c_char]) -> String {
    let bytes: Vec<u8> = b.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

/// ADL's vendor field is unreliable on Windows; read it from the UDID ("PCI_VEN_1002&…").
fn vendor_from_udid(udid: &str) -> Option<u32> {
    let i = udid.find("PCI_VEN_")?;
    let hex: String = udid[i + 8..].chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    u32::from_str_radix(&hex, 16).ok()
}

/// Integrated Ryzen graphics report as "AMD Radeon(TM) Graphics".
pub fn looks_integrated(name: &str) -> bool {
    name.contains("(TM) Graphics")
}

impl AmdGpu {
    /// Open the discrete Radeon (or the first adapter whose name contains `name_hint`).
    pub fn open(name_hint: Option<&str>) -> Result<Self> {
        let lib = unsafe { Library::new("atiadlxx.dll") }.map_err(|e| HwError::NotFound(format!("AMD driver library not found: {e}")))?;
        let mut ctx: Ctx = std::ptr::null_mut();
        unsafe {
            let create = lib.get::<FnCreate>(b"ADL2_Main_Control_Create\0").map_err(|e| HwError::NotFound(e.to_string()))?;
            let r = create(adl_malloc, 1, &mut ctx);
            if r != ADL_OK {
                return Err(HwError::NotFound(format!("ADL init failed ({r})")));
            }
        }
        let mut gpu = AmdGpu { lib, ctx, info: GpuInfo { name: String::new(), adapter_index: -1, bus: -1, udid: String::new() } };
        let adapters = gpu.adapters()?;
        let pick = match name_hint {
            Some(h) => adapters.iter().find(|a| a.name.contains(h)),
            None => adapters.iter().find(|a| !looks_integrated(&a.name)),
        }
        .or_else(|| adapters.first())
        .cloned()
        .ok_or_else(|| HwError::NotFound("no AMD graphics adapter found".into()))?;
        gpu.info = pick;
        Ok(gpu)
    }

    /// AMD adapters, one per physical GPU (ADL lists one entry per display output).
    pub fn adapters(&self) -> Result<Vec<GpuInfo>> {
        unsafe {
            let count_fn = self.lib.get::<FnCount>(b"ADL2_Adapter_NumberOfAdapters_Get\0").map_err(|e| HwError::NotFound(e.to_string()))?;
            let info_fn = self.lib.get::<FnInfo>(b"ADL2_Adapter_AdapterInfo_Get\0").map_err(|e| HwError::NotFound(e.to_string()))?;
            let mut n: c_int = 0;
            if count_fn(self.ctx, &mut n) != ADL_OK || n <= 0 {
                return Ok(vec![]);
            }
            let mut infos: Vec<AdapterInfo> = (0..n).map(|_| std::mem::zeroed()).collect();
            let bytes = (std::mem::size_of::<AdapterInfo>() * n as usize) as c_int;
            if info_fn(self.ctx, infos.as_mut_ptr(), bytes) != ADL_OK {
                return Ok(vec![]);
            }
            let mut out: Vec<GpuInfo> = Vec::new();
            for a in &infos {
                let udid = cstr(&a.udid);
                if udid.is_empty() || vendor_from_udid(&udid) != Some(AMD_VENDOR) {
                    continue;
                }
                if out.iter().any(|g| g.bus == a.bus) {
                    continue;
                }
                out.push(GpuInfo { name: cstr(&a.adapter_name), adapter_index: a.adapter_index, bus: a.bus, udid });
            }
            Ok(out)
        }
    }

    pub fn temps(&self) -> Result<GpuTemps> {
        let mut data: Box<PmLogDataOutput> = Box::new(unsafe { std::mem::zeroed() });
        data.size = std::mem::size_of::<PmLogDataOutput>() as c_int;
        let r = unsafe {
            let f = self.lib.get::<FnPmLog>(b"ADL2_New_QueryPMLogData_Get\0").map_err(|e| HwError::NotFound(e.to_string()))?;
            f(self.ctx, self.info.adapter_index, &mut *data)
        };
        if r != ADL_OK {
            return Err(HwError::NotFound(format!("GPU sensor read failed ({r})")));
        }
        let get = |i: usize, max: f32| {
            let s = data.sensors[i];
            let v = s.value as f32;
            (s.supported != 0 && v > 0.0 && v < max).then_some(v)
        };
        Ok(GpuTemps {
            core: get(TEMP_EDGE, 150.0).or_else(|| get(TEMP_GFX, 150.0)),
            hotspot: get(TEMP_HOTSPOT, 150.0),
            memory: get(TEMP_MEM, 150.0),
            fan_rpm: get(FAN_RPM, 10_000.0).or(if data.sensors[FAN_RPM].supported != 0 { Some(0.0) } else { None }),
        })
    }
}

impl AmdGpu {
    fn i2c(&self, addr7: u8, reg: u8, action: c_int, byte: &mut u8) -> Result<()> {
        let mut buf = [*byte as c_char; 4];
        let mut t = AdlI2c {
            size: std::mem::size_of::<AdlI2c>() as c_int,
            line: I2C_LINE_OEM,
            address: (addr7 as c_int) << 1,
            offset: reg as c_int,
            action,
            speed: 100,
            data_size: 1,
            data: buf.as_mut_ptr(),
        };
        let r = unsafe {
            let f = self.lib.get::<FnI2c>(b"ADL2_Display_WriteAndReadI2C\0").map_err(|e| HwError::NotFound(e.to_string()))?;
            f(self.ctx, self.info.adapter_index, &mut t)
        };
        if r != ADL_OK {
            return Err(HwError::NotFound(format!("GPU I2C {} 0x{addr7:02x}/0x{reg:02x} failed ({r})", if action == I2C_ACTION_READ { "read" } else { "write" })));
        }
        *byte = buf[0] as u8;
        Ok(())
    }

    /// Read one register of a chip on the card's OEM I2C line (the lighting controller lives there).
    pub fn i2c_read(&self, addr7: u8, reg: u8) -> Result<u8> {
        let mut b = 0;
        self.i2c(addr7, reg, I2C_ACTION_READ, &mut b)?;
        Ok(b)
    }

    pub fn i2c_write(&self, addr7: u8, reg: u8, value: u8) -> Result<()> {
        let mut b = value;
        self.i2c(addr7, reg, I2C_ACTION_WRITE, &mut b)
    }

    /// Sapphire cards with a "Nitro Glow v3" light controller: make the card's lights follow
    /// its 3-pin ARGB cable. Returns `Ok(None)` for cards we don't know (nothing is sent),
    /// `Ok(Some(true))` if it was switched, `Ok(Some(false))` if it already followed the cable.
    pub fn sapphire_follow_cable(&self) -> Result<Option<bool>> {
        if !SAPPHIRE_GLOW_V3.contains(&self.info.pci_ids().unwrap_or_default()) {
            return Ok(None);
        }
        match self.i2c_read(SAPPHIRE_GLOW_ADDR, SAPPHIRE_REG_EXTERNAL)? {
            1 => Ok(Some(false)),
            0 => {
                self.i2c_write(SAPPHIRE_GLOW_ADDR, SAPPHIRE_REG_EXTERNAL, 1)?;
                Ok(Some(true))
            }
            v => Err(HwError::NotFound(format!("card lighting controller answered {v}; left alone"))),
        }
    }
}

/// (device, subsystem vendor, subsystem device) of cards known to use the Glow v3 controller.
const SAPPHIRE_GLOW_V3: [(u16, u16, u16); 1] = [(0x7590, 0x1DA2, 0x493E)]; // PURE RX 9060 XT
const SAPPHIRE_GLOW_ADDR: u8 = 0x28;
const SAPPHIRE_REG_EXTERNAL: u8 = 0x0F;

impl Drop for AmdGpu {
    fn drop(&mut self) {
        unsafe {
            if let Ok(f) = self.lib.get::<FnDestroy>(b"ADL2_Main_Control_Destroy\0") {
                f(self.ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_sizes_match_adl() {
        assert_eq!(std::mem::size_of::<AdapterInfo>(), 1572);
        assert_eq!(std::mem::size_of::<PmLogDataOutput>(), 4 + 256 * 8);
    }

    #[test]
    fn vendor_parsing() {
        assert_eq!(vendor_from_udid(r"PCI_VEN_1002&DEV_7590&SUBSYS_493E1DA2&REV_C0_6&..."), Some(0x1002));
        assert_eq!(vendor_from_udid("nothing"), None);
    }

    #[test]
    fn igpu_detection() {
        assert!(looks_integrated("AMD Radeon(TM) Graphics"));
        assert!(!looks_integrated("AMD Radeon RX 9060 XT"));
    }
}
