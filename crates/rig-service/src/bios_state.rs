//! Crash safety: while we control a fan, its original BIOS settings are kept on disk.
//! If the service dies without releasing, the next start restores them first.

use crate::paths::{bios_state_file, log};
use rig_hw::nct6799::{Nct6799, FAN_COUNT};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    fans: Vec<SavedFan>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct SavedFan {
    index: usize,
    mode: u8,
    cmd: u8,
}

pub struct BiosState {
    last: [Option<(u8, u8)>; FAN_COUNT],
}

impl BiosState {
    /// Restore anything a previous run left in manual mode. Call before controlling fans.
    pub fn recover(chip: &mut Nct6799) -> Self {
        let path = bios_state_file();
        if let Ok(text) = std::fs::read_to_string(&path) {
            match toml::from_str::<Saved>(&text) {
                Ok(saved) if !saved.fans.is_empty() => {
                    for f in &saved.fans {
                        chip.adopt_saved(f.index, f.mode, f.cmd);
                    }
                    chip.release_all();
                    log(format!("Recovered from an unclean stop: gave {} fan output(s) back to the BIOS", saved.fans.len()));
                }
                Ok(_) => {}
                Err(e) => log(format!("Ignoring unreadable {}: {e}", path.display())),
            }
            let _ = std::fs::remove_file(&path);
        }
        Self { last: [None; FAN_COUNT] }
    }

    /// Write the chip's saved BIOS settings to disk whenever they change.
    pub fn sync(&mut self, chip: &Nct6799) {
        let now = chip.saved_state();
        if now == self.last {
            return;
        }
        let path = bios_state_file();
        let fans: Vec<SavedFan> = now
            .iter()
            .enumerate()
            .filter_map(|(index, s)| s.map(|(mode, cmd)| SavedFan { index, mode, cmd }))
            .collect();
        let result = if fans.is_empty() {
            std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        } else {
            let text = toml::to_string(&Saved { fans }).unwrap_or_default();
            let tmp = path.with_extension("toml.tmp");
            std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path))
        };
        match result {
            Ok(()) => self.last = now,
            Err(e) => log(format!("Couldn't save BIOS fan state: {e}")),
        }
    }
}
