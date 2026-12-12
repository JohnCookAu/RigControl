//! Where the service keeps its files, and a tiny log.

use std::io::Write;
use std::path::PathBuf;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("RigControl")
}

pub fn config_file() -> PathBuf {
    data_dir().join("config.toml")
}

/// BIOS fan settings saved while we control fans; removed after a clean release.
pub fn bios_state_file() -> PathBuf {
    data_dir().join("bios-fan-state.toml")
}

/// Hourly sensor summaries, one JSON object per line, 30 days.
pub fn history_file() -> PathBuf {
    data_dir().join("history.jsonl")
}

pub fn log_file() -> PathBuf {
    data_dir().join("service.log")
}

pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    base.join("RigControl")
}

/// Local time as (weekday Monday=0, minute of day, "YYYY-MM-DD HH:MM:SS").
pub fn local_now() -> (usize, u16, String) {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let weekday = (t.wDayOfWeek as usize + 6) % 7; // Windows: 0 = Sunday
    let stamp = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    (weekday, t.wHour * 60 + t.wMinute, stamp)
}

const MAX_LOG: u64 = 1024 * 1024;

pub fn log(msg: impl AsRef<str>) {
    let path = log_file();
    let _ = std::fs::create_dir_all(data_dir());
    if std::fs::metadata(&path).map(|m| m.len() > MAX_LOG).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    let line = format!("{}  {}\n", local_now().2, msg.as_ref());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
    if crate::CONSOLE.load(std::sync::atomic::Ordering::Relaxed) {
        print!("{line}");
    }
}
