//! Messages between the service and its clients (tray app, rigctl, later the web remote).
//! Transport: the local named pipe `\\.\pipe\rigcontrol`, one JSON object per line each way.

use crate::config::Config;
use serde::{Deserialize, Serialize};

pub const PIPE_NAME: &str = r"\\.\pipe\rigcontrol";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Request {
    Status,
    GetConfig,
    /// Replace the whole config (validated before it's used or saved).
    SetConfig(Config),
    SetProfile(String),
    /// Hand every fan back to the BIOS until `Resume` (e.g. while benchmarking).
    Pause,
    Resume,
    /// Last 10 minutes per second, plus hourly summaries (30 days).
    History,
    /// Change the active profile's lighting (palette, brightness, effect, speed).
    SetLighting(LightingPatch),
    /// Lights off (true) or back to the profile's lighting (false). Remembered.
    SetLightsOff(bool),
}

/// Only the fields given are changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LightingPatch {
    #[serde(default)]
    pub palette: Option<String>,
    #[serde(default)]
    pub colors: Option<Vec<String>>,
    #[serde(default)]
    pub brightness: Option<u8>,
    #[serde(default)]
    pub speed: Option<u8>,
    #[serde(default)]
    pub effect: Option<crate::config::Effect>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Response {
    Status(Status),
    Config(Config),
    History(HistoryData),
    Ok,
    Error(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub profile: String,
    pub paused: bool,
    /// Safety override active: every fan at 100 %.
    pub panic: bool,
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub board_temp: Option<f32>,
    pub channels: Vec<ChannelStatus>,
    /// Latest hardware problem, if any.
    pub error: Option<String>,
    pub uptime_secs: u64,
    /// What the lights are doing, e.g. "Forest pulse (streamed)" or "Off (night)".
    #[serde(default)]
    pub lights: String,
    /// The service's own CPU use, % of the whole PC, over the last ~10 s.
    #[serde(default)]
    pub own_cpu_pct: f32,
    #[serde(default)]
    pub own_mem_mb: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryData {
    /// Fan channel names, in the order of each point's fan values.
    pub channels: Vec<String>,
    pub recent: Vec<crate::history::Point>,
    /// Oldest first; the last one may be the hour still in progress.
    pub hours: Vec<crate::history::Hour>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelStatus {
    pub id: String,
    pub name: String,
    pub header: String,
    pub rpm: Option<f32>,
    /// Duty the chip is actually outputting, %.
    pub duty: f32,
    /// True while RigControl drives it; false = BIOS curve.
    pub controlled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape_is_stable() {
        let j = serde_json::to_string(&Request::SetProfile("Gaming".into())).unwrap();
        assert_eq!(j, r#"{"type":"set_profile","data":"Gaming"}"#);
        let j = serde_json::to_string(&Request::Status).unwrap();
        assert_eq!(j, r#"{"type":"status"}"#);
        let back: Response = serde_json::from_str(r#"{"type":"ok"}"#).unwrap();
        assert_eq!(back, Response::Ok);
    }
}
