//! Hardware access through the PawnIO driver.
//!
//! PawnIO is a signed kernel driver that only runs signed "modules", small programs that
//! each allow a narrow set of hardware operations. We use two, shipped in `modules/`
//! (from PawnIO.Modules 0.2.12, see `modules/COPYING-PawnIO.Modules`):
//!
//! * `LpcIO.bin` — Super I/O port access, for the Nuvoton NCT6799D fan/temperature chip.
//! * `AMDFamily17.bin` — AMD SMN register reads, for Ryzen CPU temperatures.
//!
//! Every hardware access holds the same named mutexes other monitoring tools
//! (LibreHardwareMonitor, HWiNFO, OpenRGB) use, so they don't trip over each other.
//!
//! Using PawnIO needs administrator rights.

pub mod amd;
pub mod amd_gpu;
pub mod hid;
pub mod lpc;
pub mod mutex;
pub mod nct6799;
pub mod pawnio;
pub mod polychrome;

#[derive(Debug, thiserror::Error)]
pub enum HwError {
    #[error("PawnIO isn't installed or couldn't be loaded: {0}")]
    NoPawnIo(String),
    #[error("PawnIO call {call} failed with HRESULT {hr:#010x}{hint}")]
    PawnIo { call: String, hr: i32, hint: &'static str },
    #[error("timed out waiting for another program to release {0}")]
    MutexTimeout(&'static str),
    #[error("{0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, HwError>;
