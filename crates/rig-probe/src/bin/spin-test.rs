//! `spin-test [output-file]` — find which chip fan output drives which fans.
//!
//! For each output that has a spinning fan, it raises that output to 100 % for a few
//! seconds, sees which RPM readings jump, then hands the output back to the BIOS and
//! checks the BIOS settings were restored. It only ever speeds fans *up*.
//! Needs administrator rights.

use rig_hw::amd::AmdCpu;
use rig_hw::nct6799::{Nct6799, Snapshot, FAN_COUNT};
use std::fmt::Write as _;
use std::time::Duration;

const SPIN_SECS: u64 = 8;
const SETTLE_SECS: u64 = 10;

fn main() {
    let mut out = String::new();
    if let Err(e) = run(&mut out) {
        let _ = writeln!(out, "\nSTOPPED: {e}");
    }
    print!("{out}");
    if let Some(path) = std::env::args().nth(1) {
        let _ = std::fs::write(path, &out);
    }
}

fn rpm(s: &Snapshot, i: usize) -> f32 {
    s.fan_rpm[i].unwrap_or(0.0)
}

/// Average two snapshots a second apart to smooth tach jitter.
fn settled(chip: &Nct6799) -> rig_hw::Result<Snapshot> {
    let a = chip.snapshot()?;
    std::thread::sleep(Duration::from_secs(1));
    let mut b = chip.snapshot()?;
    for i in 0..FAN_COUNT {
        b.fan_rpm[i] = Some((rpm(&a, i) + rpm(&b, i)) / 2.0);
    }
    Ok(b)
}

fn run(out: &mut String) -> rig_hw::Result<()> {
    let mut chip = Nct6799::detect()?;
    let cpu = AmdCpu::open().ok();
    let _ = writeln!(out, "Spin test on NCT6799D (base {:#06x})\n", chip.base);

    let base = settled(&chip)?;
    let targets: Vec<usize> = (0..FAN_COUNT).filter(|&i| rpm(&base, i) > 100.0).collect();
    let _ = writeln!(out, "Outputs with a spinning fan: {:?}", targets.iter().map(|i| i + 1).collect::<Vec<_>>());

    for &t in &targets {
        let before = settled(&chip)?;
        let mode_before = before.fan_mode[t];
        let _ = writeln!(out, "\n== Fan output #{} ==  BIOS duty {:.0}%, mode {:#04x}", t + 1, before.fan_duty[t], mode_before);

        chip.set_duty(t, 100.0)?;
        std::thread::sleep(Duration::from_secs(SPIN_SECS));
        let during = settled(&chip);
        // Always hand back before looking at results, even if the read failed.
        chip.release(t)?;
        let during = during?;

        for i in 0..FAN_COUNT {
            let (b, d) = (rpm(&before, i), rpm(&during, i));
            if b > 0.0 || d > 0.0 {
                let jump = d - b;
                let flag = if i == t && jump > 150.0 { "  <-- responds" } else if jump > 150.0 { "  (also rose)" } else { "" };
                let _ = writeln!(out, "  output #{}: {:5.0} -> {:5.0} rpm ({:+.0}){flag}", i + 1, b, d, jump);
            }
        }
        let _ = writeln!(out, "  duty while held: {:.0}%", during.fan_duty[t]);

        std::thread::sleep(Duration::from_secs(SETTLE_SECS));
        let after = settled(&chip)?;
        let restored = after.fan_mode[t] == mode_before;
        let _ = writeln!(
            out,
            "  handed back: mode {:#04x} ({}), duty {:.0}%, {:.0} rpm",
            after.fan_mode[t],
            if restored { "BIOS control restored" } else { "MODE NOT RESTORED" },
            after.fan_duty[t],
            rpm(&after, t)
        );
        if let Some(c) = &cpu {
            if let Ok(tt) = c.temps() {
                let _ = writeln!(out, "  CPU {:.1} °C", tt.tctl);
            }
        }
    }

    chip.release_all();
    let _ = writeln!(out, "\nDone. All outputs back under BIOS control.");
    Ok(())
}
