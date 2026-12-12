//! Sapphire graphics card lighting (Nitro Glow v3 controller at I2C 0x28 on the card's OEM line).
//! Usage: gpu-light            read-only status
//!        gpu-light external   follow the 3-pin ARGB cable (motherboard / hub)
//!        gpu-light own        let the card run its own effect again
//! Only talks to the card if its PCI ids are the Sapphire PURE RX 9060 XT (1002:7590, 1DA2:493E).

use rig_hw::amd_gpu::AmdGpu;

const ADDR: u8 = 0x28;
const REG_EXTERNAL: u8 = 0x0F;
const REG_MODE: u8 = 0x10;
const MODES: [&str; 8] = ["rainbow", "runway", "colour cycle", "serial", "Sapphire blue", "audio", "static (custom)", "off"];

fn status(g: &AmdGpu) {
    let r = |reg| g.i2c_read(ADDR, reg).map(|v| v.to_string()).unwrap_or_else(|e| format!("({e})"));
    let ext = g.i2c_read(ADDR, REG_EXTERNAL);
    let mode = g.i2c_read(ADDR, REG_MODE);
    println!("  external control: {}", match ext { Ok(1) => "on (follows the ARGB cable)".into(), Ok(0) => "off (card runs its own effect)".into(), Ok(v) => format!("unexpected {v}"), Err(e) => e.to_string() });
    println!("  card effect:      {}", match mode { Ok(m) if (m as usize) < MODES.len() => MODES[m as usize].to_string(), Ok(m) => format!("unknown {m}"), Err(e) => e.to_string() });
    println!("  colour R,G,B:     {}, {}, {}   brightness: {}", r(0x1A), r(0x1B), r(0x1C), r(0x3E));
}

fn main() {
    let g = AmdGpu::open(None).expect("open AMD graphics");
    let ids = g.info.pci_ids();
    println!("{}  ids {:04x?}", g.info.name, ids);
    if ids != Some((0x7590, 0x1DA2, 0x493E)) {
        eprintln!("Not the Sapphire PURE RX 9060 XT; refusing to touch its I2C bus.");
        std::process::exit(1);
    }
    println!("before:");
    status(&g);
    let want = match std::env::args().nth(1).as_deref() {
        None => return,
        Some("external") => 1,
        Some("own") => 0,
        Some(x) => { eprintln!("unknown argument {x}"); std::process::exit(2) }
    };
    // Only write if the controller answered sanely, so we never poke something unexpected.
    match g.i2c_read(ADDR, REG_EXTERNAL) {
        Ok(0) | Ok(1) => {}
        other => { eprintln!("controller didn't answer as expected ({other:?}); not writing"); std::process::exit(1) }
    }
    g.i2c_write(ADDR, REG_EXTERNAL, want).expect("write");
    std::thread::sleep(std::time::Duration::from_millis(200));
    println!("after:");
    status(&g);
}
