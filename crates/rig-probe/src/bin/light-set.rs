//! Set every present lighting header to one static colour and leave it there (no restore).
//! Usage: light-set [RRGGBB]   (default 00C850, a clear green)
//! Not saved to the board's flash, so a full power-off brings back the old effect.

use rig_hw::polychrome::{HwMode, Polychrome};

fn main() {
    let hex = std::env::args().nth(1).unwrap_or_else(|| "00C850".into());
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).expect("colour must be RRGGBB hex");
    let rgb = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
    let mut p = Polychrome::open().expect("open");
    let zones = p.zones.clone();
    for z in &zones {
        p.set_mode(z.index, HwMode::Static, rgb, 0).expect("write");
        println!("{} -> static #{hex}", z.name);
    }
}
