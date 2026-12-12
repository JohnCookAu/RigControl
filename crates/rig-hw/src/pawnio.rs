//! Thin wrapper over PawnIOLib.dll (installed with PawnIO).
//!
//! The DLL is loaded at runtime rather than linked, so RigControl still starts and can
//! explain the problem when PawnIO is missing.

use crate::{HwError, Result};
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_void, CString};
use std::sync::{Arc, OnceLock};

type Handle = *mut c_void;
type FnOpen = unsafe extern "system" fn(*mut Handle) -> i32;
type FnLoad = unsafe extern "system" fn(Handle, *const u8, usize) -> i32;
type FnExecute = unsafe extern "system" fn(Handle, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type FnClose = unsafe extern "system" fn(Handle) -> i32;

const DLL_PATH: &str = r"C:\Program Files\PawnIO\PawnIOLib.dll";
const E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;

fn lib() -> Result<Arc<Library>> {
    static LIB: OnceLock<std::result::Result<Arc<Library>, String>> = OnceLock::new();
    LIB.get_or_init(|| unsafe { Library::new(DLL_PATH) }.map(Arc::new).map_err(|e| e.to_string()))
        .clone()
        .map_err(HwError::NoPawnIo)
}

fn check(call: &str, hr: i32) -> Result<()> {
    if hr >= 0 {
        return Ok(());
    }
    let hint = if hr == E_ACCESSDENIED { " (run as administrator)" } else { "" };
    Err(HwError::PawnIo { call: call.to_string(), hr, hint })
}

/// One PawnIO executor with one module loaded into it.
pub struct Module {
    lib: Arc<Library>,
    handle: Handle,
    name: &'static str,
}

// The executor handle is a kernel file handle; PawnIO serialises calls on it.
unsafe impl Send for Module {}

impl Module {
    pub fn load(name: &'static str, blob: &[u8]) -> Result<Self> {
        let lib = lib()?;
        let mut handle: Handle = std::ptr::null_mut();
        unsafe {
            let open: Symbol<FnOpen> = lib.get(b"pawnio_open\0").map_err(|e| HwError::NoPawnIo(e.to_string()))?;
            check("pawnio_open", open(&mut handle))?;
        }
        let m = Module { lib, handle, name };
        unsafe {
            let load: Symbol<FnLoad> = m.lib.get(b"pawnio_load\0").map_err(|e| HwError::NoPawnIo(e.to_string()))?;
            check(&format!("pawnio_load({name})"), load(m.handle, blob.as_ptr(), blob.len()))?;
        }
        Ok(m)
    }

    /// Call one of the module's `ioctl_*` functions.
    pub fn execute(&self, func: &str, input: &[u64], out_len: usize) -> Result<Vec<u64>> {
        let cname = CString::new(func).expect("ioctl names are plain ASCII");
        let mut out = vec![0u64; out_len];
        let mut written = 0usize;
        let hr = unsafe {
            let exec: Symbol<FnExecute> =
                self.lib.get(b"pawnio_execute\0").map_err(|e| HwError::NoPawnIo(e.to_string()))?;
            exec(self.handle, cname.as_ptr(), input.as_ptr(), input.len(), out.as_mut_ptr(), out.len(), &mut written)
        };
        check(&format!("{}::{func}", self.name), hr)?;
        out.truncate(written.min(out_len));
        Ok(out)
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            if let Ok(close) = self.lib.get::<FnClose>(b"pawnio_close\0") {
                close(self.handle);
            }
        }
    }
}
