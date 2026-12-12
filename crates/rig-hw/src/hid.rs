//! Minimal USB HID access through the Windows HID class driver (no admin needed).

use crate::{HwError, Result};
use std::ffi::c_void;
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetHidGuid;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const ERROR_IO_PENDING: u32 = 997;

/// Device paths of present HID devices whose path contains `vid_xxxx&pid_xxxx`.
pub fn find(vid: u16, pid: u16) -> Vec<String> {
    let needle = format!("vid_{vid:04x}&pid_{pid:04x}");
    let mut out = Vec::new();
    unsafe {
        let mut guid: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set as isize == -1 {
            return out;
        }
        let mut i = 0;
        loop {
            let mut ifd: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            ifd.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, i, &mut ifd) == 0 {
                break;
            }
            i += 1;
            let mut need = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &ifd, std::ptr::null_mut(), 0, &mut need, std::ptr::null_mut());
            if need == 0 {
                continue;
            }
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            let det = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*det).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &ifd, det, need, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                continue;
            }
            let p = std::ptr::addr_of!((*det).DevicePath) as *const u16;
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            if path.to_ascii_lowercase().contains(&needle) {
                out.push(path);
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

pub struct HidDevice {
    h: HANDLE,
    ev: HANDLE,
    pub path: String,
}

unsafe impl Send for HidDevice {}

impl HidDevice {
    pub fn open(path: &str) -> Result<Self> {
        let w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let h = CreateFileW(
                w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return Err(HwError::NotFound(format!("couldn't open light controller (error {})", GetLastError())));
            }
            let ev = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
            Ok(HidDevice { h, ev, path: path.to_string() })
        }
    }

    fn io(&self, write: bool, buf: &mut [u8], timeout_ms: u32) -> Result<usize> {
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = self.ev;
            let mut n = 0u32;
            let ok = if write {
                WriteFile(self.h, buf.as_ptr(), buf.len() as u32, &mut n, &mut ov)
            } else {
                ReadFile(self.h, buf.as_mut_ptr() as *mut c_void as *mut u8, buf.len() as u32, &mut n, &mut ov)
            };
            if ok == 0 {
                let e = GetLastError();
                if e != ERROR_IO_PENDING {
                    return Err(HwError::NotFound(format!("light controller {} failed (error {e})", if write { "write" } else { "read" })));
                }
                if WaitForSingleObject(self.ev, timeout_ms) != WAIT_OBJECT_0 {
                    CancelIo(self.h);
                    GetOverlappedResult(self.h, &ov, &mut n, 1);
                    return Err(HwError::NotFound("light controller didn't answer".into()));
                }
                if GetOverlappedResult(self.h, &ov, &mut n, 0) == 0 {
                    return Err(HwError::NotFound(format!("light controller I/O failed (error {})", GetLastError())));
                }
            }
            Ok(n as usize)
        }
    }

    /// Write one output report (`buf[0]` is the report ID).
    pub fn write(&self, buf: &[u8]) -> Result<()> {
        let mut b = buf.to_vec();
        self.io(true, &mut b, 500).map(|_| ())
    }

    /// Read one input report into `buf` (`buf[0]` receives the report ID).
    pub fn read(&self, buf: &mut [u8], timeout_ms: u32) -> Result<usize> {
        self.io(false, buf, timeout_ms)
    }
}

impl Drop for HidDevice {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.h);
            CloseHandle(self.ev);
        }
    }
}
