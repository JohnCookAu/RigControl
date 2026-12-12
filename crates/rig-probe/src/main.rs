//! `rig-probe [output-file]` — read-only check of everything RigControl reads.
//! Never writes a fan duty. Needs administrator rights (PawnIO).

use rig_hw::amd::AmdCpu;
use rig_hw::nct6799::{Nct6799, FAN_COUNT};
use std::fmt::Write as _;

fn main() {
    let mut out = String::new();
    run(&mut out);
    print!("{out}");
    if let Some(path) = std::env::args().nth(1) {
        if let Err(e) = std::fs::write(&path, &out) {
            eprintln!("couldn't write {path}: {e}");
        }
    }
}

fn run(out: &mut String) {
    let _ = writeln!(out, "RigControl probe (read-only)\n");

    match Nct6799::detect() {
        Ok(chip) => {
            let _ = writeln!(out, "Super I/O: NCT6799D on slot {} · monitor base {:#06x}", chip.slot, chip.base);
            for pass in 1..=2 {
                match chip.snapshot() {
                    Ok(s) => {
                        let _ = writeln!(out, "\n-- read {pass} --");
                        for i in 0..FAN_COUNT {
                            let rpm = s.fan_rpm[i].map_or("  --  ".to_string(), |r| format!("{r:6.0}"));
                            let _ = writeln!(
                                out,
                                "Fan #{}  {rpm} rpm   duty {:5.1}%   mode reg {:#04x}",
                                i + 1,
                                s.fan_duty[i],
                                s.fan_mode[i]
                            );
                        }
                        for t in &s.temps {
                            let _ = writeln!(out, "Temp {:<13} source {:>2}  {:5.1} °C", t.label, t.source, t.celsius);
                        }
                    }
                    Err(e) => {
                        let _ = writeln!(out, "snapshot failed: {e}");
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            // `chip` drops here; it never took control of a fan, so nothing is restored.
        }
        Err(e) => {
            let _ = writeln!(out, "Super I/O: {e}");
        }
    }

    let _ = writeln!(out);
    match rig_hw::amd_gpu::AmdGpu::open(None) {
        Ok(g) => {
            if let Ok(list) = g.adapters() {
                for a in list {
                    let _ = writeln!(out, "GPU adapter: {} (index {}, bus {})", a.name, a.adapter_index, a.bus);
                }
            }
            let _ = writeln!(out, "Using: {}", g.info.name);
            match g.temps() {
                Ok(t) => {
                    let f = |v: Option<f32>| v.map_or("--".into(), |v| format!("{v:.0}"));
                    let _ = writeln!(
                        out,
                        "GPU core {} °C · hot spot {} °C · memory {} °C · fan {} rpm",
                        f(t.core),
                        f(t.hotspot),
                        f(t.memory),
                        f(t.fan_rpm)
                    );
                }
                Err(e) => {
                    let _ = writeln!(out, "GPU temps: {e}");
                }
            }
        }
        Err(e) => {
            let _ = writeln!(out, "GPU: {e}");
        }
    }

    let _ = writeln!(out);
    match AmdCpu::open().and_then(|c| c.temps()) {
        Ok(t) => {
            let _ = writeln!(out, "CPU Tctl/Tdie {:.1} °C", t.tctl);
            for (i, c) in t.ccds.iter().enumerate() {
                let _ = writeln!(out, "CPU CCD{} {:.1} °C", i + 1, c);
            }
        }
        Err(e) => {
            let _ = writeln!(out, "CPU temps: {e}");
        }
    }
}
