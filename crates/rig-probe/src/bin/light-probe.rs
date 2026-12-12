//! Read-only look at the ASRock light controller: zones, LED counts, current effect.
//! Changes nothing.

use rig_hw::polychrome::Polychrome;

fn main() {
    let found = rig_hw::hid::find(rig_hw::polychrome::VID, rig_hw::polychrome::PID);
    for p in &found {
        println!("HID path: {p}");
    }
    match Polychrome::open() {
        Ok(p) => {
            if let Ok(raw) = p.raw_headers() {
                for (k, r) in raw {
                    let label = if k & 0x80 != 0 { format!("zone {}", k & 7) } else { format!("header cfg {k}") };
                    let hex: Vec<String> = r[..20].iter().map(|b| format!("{b:02x}")).collect();
                    println!("  {label:<13} {}", hex.join(" "));
                }
            }
            println!("Zones reported by the controller:");
            for z in &p.zones {
                println!(
                    "  {:<10} index {}  LEDs {:>3}  mode {:#04x}  colour #{:02X}{:02X}{:02X}  speed {:#04x}",
                    z.name, z.index, z.leds, z.mode, z.color[0], z.color[1], z.color[2], z.speed
                );
            }
        }
        Err(e) => println!("Couldn't open: {e}"),
    }
}
