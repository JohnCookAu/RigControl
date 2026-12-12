//! Diagnose why writes don't show: set each ARGB zone to static green in turn, read the
//! zone state back, then restore every zone and the swap mask.

use rig_hw::polychrome::{HwMode, Polychrome};
use std::time::Duration;

fn main() {
    let mut p = Polychrome::open().expect("open");
    let swap = p.rg_swap().unwrap_or(0);
    let before = p.zones.clone();
    let hold: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    for z in before.iter().filter(|z| rig_hw::polychrome::is_addressable(z.index)) {
        p.set_mode(z.index, HwMode::Static, [0x2E, 0x6B, 0x45], 0).expect("write");
        std::thread::sleep(Duration::from_millis(300));
        let raw = p.raw_headers().expect("read");
        let line = raw.iter().find(|(k, _)| *k == (0x80 | z.index)).map(|(_, r)| r[..12].iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "));
        println!("{} set to static green -> reads back: {}", z.name, line.unwrap_or_default());
        std::thread::sleep(Duration::from_secs(hold));
        p.set_mode(z.index, HwMode::Rainbow, z.color, z.speed).expect("restore");
    }
    p.set_rg_swap(swap).expect("swap");
    println!("restored; swap mask back to {swap:#04x}");
}
