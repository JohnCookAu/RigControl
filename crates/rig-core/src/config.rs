//! The settings file. Everything the user can rearrange lives here: which board
//! headers are shown and what they're called, which temperature each follows,
//! lighting zones, and profiles (fan curves + lighting + night schedule).
//!
//! Stored as TOML. `Config::default()` is the PC this was built for, as wired on 2026-12-12.

use crate::curve::Curve;
use crate::safety::SafetyRules;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("couldn't read or write the settings file: {0}")]
    Io(#[from] std::io::Error),
    #[error("settings file has a mistake in it: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("couldn't save settings: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Name shown in the app and on the iPad, e.g. "Sam's PC".
    #[serde(default = "default_pc_name")]
    pub pc_name: String,
    pub safety: SafetyRules,
    pub active_profile: String,
    /// Switch the graphics card's lights to follow its ARGB cable at every start
    /// (Sapphire cards ship running their own rainbow).
    #[serde(default = "yes")]
    pub gpu_follows_cable: bool,
    /// Lights switched off by hand (tray, app or iPad), whatever the profile says.
    #[serde(default)]
    pub lights_off: bool,
    pub channels: Vec<FanChannel>,
    pub zones: Vec<LightZone>,
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub remote: RemoteAccess,
}

/// One fan header (or a hub on one header) as shown in the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FanChannel {
    /// Stable id used by profiles, e.g. "case".
    pub id: String,
    /// Name shown in the app, e.g. "Case fans".
    pub name: String,
    /// Header label printed on the board, e.g. "CHA_FAN1". Display only.
    pub header: String,
    /// What's plugged in, e.g. "7 fans on hub". Display only.
    #[serde(default)]
    pub note: String,
    /// Fan output index on the Super I/O chip (0–6 on the NCT6799D).
    pub chip_index: u8,
    /// False until a spin test has confirmed `chip_index` is this header.
    #[serde(default)]
    pub confirmed: bool,
    /// Hidden channels stay under BIOS control.
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

fn default_pc_name() -> String {
    "My PC".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TempSource {
    Cpu,
    Gpu,
    Board,
    /// The hotter of CPU and GPU.
    HottestCpuGpu,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightZone {
    pub id: String,
    pub name: String,
    /// Lighting header on the board, as printed: "ADDR_LED1", "ADDR_LED2", "ADDR_LED3" or "RGB_LED1".
    #[serde(alias = "openrgb_zone")]
    pub header: String,
    /// LEDs to light. Unknown until set during setup; the board's own count is used until then.
    pub led_count: Option<u32>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub fans: Vec<FanSetting>,
    pub lighting: Lighting,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FanSetting {
    pub channel: String,
    pub source: TempSource,
    pub curve: Curve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Pulse,
    Breathing,
    Static,
    Wave,
    Rainbow,
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lighting {
    pub effect: Effect,
    /// Palette name for the app ("Forest", "Ocean", "Custom"…).
    pub palette: String,
    /// Colours as "#RRGGBB"; fans cycle through them.
    pub colors: Vec<String>,
    /// 1 (very slow) – 10 (fast).
    pub speed: u8,
    /// 0–100 %.
    pub brightness: u8,
    pub schedule: Option<NightSchedule>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NightSchedule {
    pub enabled: bool,
    /// "HH:MM", 24-hour.
    pub lights_off: String,
    pub lights_on: String,
    /// Monday first.
    pub days: [bool; 7],
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteAccess {
    /// Web control from the home network (iPad). Off until turned on in Settings.
    pub enabled: bool,
    pub port: Option<u16>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path)?;
        let cfg: Config = toml::from_str(&text)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Write then rename, so a crash mid-save never leaves a half-written file.
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let bad = |m: String| Err(ConfigError::Invalid(m));
        let mut seen = std::collections::HashSet::new();
        for c in &self.channels {
            if c.chip_index > 6 {
                return bad(format!("{}: chip_index must be 0–6", c.name));
            }
            if !seen.insert(c.chip_index) {
                return bad(format!("two fan channels use chip output {}", c.chip_index));
            }
        }
        if self.profile(&self.active_profile).is_none() {
            return bad(format!("active profile '{}' doesn't exist", self.active_profile));
        }
        for p in &self.profiles {
            for f in &p.fans {
                if !self.channels.iter().any(|c| c.id == f.channel) {
                    return bad(format!("profile '{}' mentions unknown fan channel '{}'", p.name, f.channel));
                }
            }
            for col in &p.lighting.colors {
                if parse_hex(col).is_none() {
                    return bad(format!("profile '{}': '{col}' isn't a #RRGGBB colour", p.name));
                }
            }
            if let Some(s) = &p.lighting.schedule {
                if parse_hhmm(&s.lights_off).is_none() || parse_hhmm(&s.lights_on).is_none() {
                    return bad(format!("profile '{}': schedule times must be HH:MM", p.name));
                }
            }
        }
        Ok(())
    }
}

pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Minutes after midnight.
pub fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl NightSchedule {
    /// Should the lights be off at this time? `weekday` 0 = Monday. Handles
    /// windows that cross midnight: an off time on Friday night counts until Saturday morning.
    pub fn lights_off_at(&self, weekday: usize, minute_of_day: u16) -> bool {
        if !self.enabled {
            return false;
        }
        let (Some(off), Some(on)) = (parse_hhmm(&self.lights_off), parse_hhmm(&self.lights_on)) else {
            return false;
        };
        let yesterday = (weekday + 6) % 7;
        if off > on {
            // e.g. 22:30 → 07:00
            (self.days[weekday] && minute_of_day >= off) || (self.days[yesterday] && minute_of_day < on)
        } else {
            self.days[weekday] && minute_of_day >= off && minute_of_day < on
        }
    }
}

/// The Forest greens. No blue at all: on these LEDs even a little blue reads as cyan.
pub const FOREST: [&str; 5] = ["#0A5A00", "#1E9600", "#00D200", "#50E600", "#28B400"];

impl Default for Config {
    fn default() -> Self {
        let ch = |id: &str, name: &str, header: &str, note: &str, idx: u8| FanChannel {
            id: id.into(),
            name: name.into(),
            header: header.into(),
            note: note.into(),
            chip_index: idx,
            confirmed: false,
            enabled: true,
        };
        // Spin test 2026-12-12: chip outputs 1, 3 and 4 each drive only their own fans.
        // 1 and 3 are the two CPU cooler fans on separate headers. Per the owner:
        // CPU_FAN1 = middle 28 mm fan, CPU_FAN2 = front 15 mm slim fan. Chip output 1 →
        // CPU_FAN1 follows the NCT6799D's standard CPUFAN input; not yet watched by eye.
        // Output 4 drives the CHA_FAN1 hub: 585 → 1,512 rpm at 100 %, so it's in PWM mode.
        let mut channels = vec![
            ch("cpu_mid", "CPU cooler · middle", "CPU_FAN1", "28 mm fan", 1),
            ch("cpu_front", "CPU cooler · front", "CPU_FAN2", "15 mm slim fan", 3),
            ch("case", "Case fans", "CHA_FAN1", "7 fans on hub · speed from rear fan", 4),
        ];
        channels[2].confirmed = true;
        let zones = vec![LightZone {
            id: "main".into(),
            name: "Fans and graphics card".into(),
            header: "ADDR_LED3".into(),
            led_count: None,
            note: "Hub L1–L7 fans, L8 graphics card".into(),
        }];

        let cpu = |pts: &[(f32, f32)]| Curve::new(pts);
        let fans = |cpu_c: Curve, case_c: Curve| {
            vec![
                FanSetting { channel: "cpu_mid".into(), source: TempSource::Cpu, curve: cpu_c.clone() },
                FanSetting { channel: "cpu_front".into(), source: TempSource::Cpu, curve: cpu_c },
                FanSetting { channel: "case".into(), source: TempSource::HottestCpuGpu, curve: case_c },
            ]
        };
        let lights = |effect, speed, brightness| Lighting {
            effect,
            palette: "Forest".into(),
            colors: FOREST.iter().map(|s| s.to_string()).collect(),
            speed,
            brightness,
            schedule: Some(NightSchedule {
                enabled: true,
                lights_off: "22:30".into(),
                lights_on: "07:00".into(),
                days: [true; 7],
            }),
        };

        let profiles = vec![
            Profile {
                name: "Quiet".into(),
                fans: fans(
                    cpu(&[(40.0, 22.0), (60.0, 35.0), (72.0, 60.0), (82.0, 90.0), (85.0, 100.0)]),
                    cpu(&[(40.0, 20.0), (60.0, 30.0), (75.0, 55.0), (85.0, 100.0)]),
                ),
                lighting: lights(Effect::Pulse, 3, 60),
            },
            Profile {
                name: "Balanced".into(),
                fans: fans(
                    cpu(&[(30.0, 25.0), (50.0, 35.0), (65.0, 58.0), (75.0, 75.0), (85.0, 100.0)]),
                    cpu(&[(30.0, 25.0), (55.0, 35.0), (70.0, 60.0), (85.0, 100.0)]),
                ),
                lighting: lights(Effect::Pulse, 4, 80),
            },
            Profile {
                name: "Gaming".into(),
                fans: fans(
                    cpu(&[(30.0, 35.0), (50.0, 50.0), (65.0, 70.0), (75.0, 90.0), (82.0, 100.0)]),
                    cpu(&[(30.0, 35.0), (55.0, 50.0), (70.0, 80.0), (80.0, 100.0)]),
                ),
                lighting: lights(Effect::Pulse, 6, 100),
            },
        ];

        Config {
            pc_name: default_pc_name(),
            safety: SafetyRules::default(),
            active_profile: "Balanced".into(),
            gpu_follows_cable: true,
            lights_off: false,
            channels,
            zones,
            profiles,
            remote: RemoteAccess::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_valid() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn round_trips_through_toml() {
        let c = Config::default();
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(c, back);
    }

    #[test]
    fn save_and_load() {
        let dir = std::env::temp_dir().join(format!("rigcontrol-test-{}", std::process::id()));
        let path = dir.join("config.toml");
        Config::default().save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), Config::default());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_duplicate_chip_index() {
        let mut c = Config::default();
        c.channels[1].chip_index = c.channels[0].chip_index;
        assert!(c.validate().is_err());
    }

    #[test]
    fn rejects_bad_colour() {
        let mut c = Config::default();
        c.profiles[0].lighting.colors.push("green".into());
        assert!(c.validate().is_err());
    }

    #[test]
    fn night_schedule_crosses_midnight() {
        let s = NightSchedule { enabled: true, lights_off: "22:30".into(), lights_on: "07:00".into(), days: [true; 7] };
        assert!(!s.lights_off_at(0, 21 * 60));
        assert!(s.lights_off_at(0, 23 * 60));
        assert!(s.lights_off_at(1, 6 * 60 + 59));
        assert!(!s.lights_off_at(1, 7 * 60));
    }

    #[test]
    fn night_schedule_respects_days() {
        // Off on school nights only (Sun–Thu nights).
        let mut days = [true; 7];
        days[4] = false; // Friday night
        days[5] = false; // Saturday night
        let s = NightSchedule { enabled: true, lights_off: "22:30".into(), lights_on: "07:00".into(), days };
        assert!(!s.lights_off_at(4, 23 * 60)); // Friday 23:00 — on
        assert!(!s.lights_off_at(5, 2 * 60)); // Saturday 02:00 (Friday's night) — on
        assert!(s.lights_off_at(6, 23 * 60)); // Sunday 23:00 — off
        assert!(s.lights_off_at(0, 2 * 60)); // Monday 02:00 (Sunday's night) — off
    }

    #[test]
    fn hex_and_time_parsing() {
        assert_eq!(parse_hex("#2E6B45"), Some((0x2E, 0x6B, 0x45)));
        assert_eq!(parse_hex("2E6B45"), None);
        assert_eq!(parse_hhmm("07:00"), Some(420));
        assert_eq!(parse_hhmm("24:00"), None);
    }
}
