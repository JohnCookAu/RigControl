//! Global named mutexes shared by Windows hardware-monitoring tools.
//! Holding them stops two programs talking to the same chip at once, which can
//! garble readings or, worse, writes.

use crate::{HwError, Result};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// Super I/O (LPC/ISA bus) access.
pub const ISA_BUS: &str = r"Global\Access_ISABUS.HTP.Method";
/// PCI config space access (AMD SMN reads go through it).
pub const PCI_BUS: &str = r"Global\Access_PCI";

pub struct NamedMutex {
    handle: HANDLE,
    name: &'static str,
}

unsafe impl Send for NamedMutex {}
unsafe impl Sync for NamedMutex {}

impl NamedMutex {
    pub fn open(name: &'static str) -> Result<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(HwError::NotFound(format!("couldn't open mutex {name}")));
        }
        Ok(Self { handle, name })
    }

    pub fn lock(&self, timeout_ms: u32) -> Result<Guard<'_>> {
        let r = unsafe { WaitForSingleObject(self.handle, timeout_ms) };
        // WAIT_ABANDONED: the previous owner exited without releasing; we own it now.
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            Ok(Guard { m: self })
        } else {
            Err(HwError::MutexTimeout(self.name))
        }
    }
}

impl Drop for NamedMutex {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

pub struct Guard<'a> {
    m: &'a NamedMutex,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.m.handle) };
    }
}
