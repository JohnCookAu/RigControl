//! Visible test on ADDR_LED3: 5 s static green (board-run), 15 s multi-green pulse
//! (PC-streamed, timed), then the zone is put back exactly as it was found.

use rig_hw::polychrome::{HwMode, Polychrome};
use std::time::{Duration, Instant};

const ZONE: &str = "ADDR_LED3";
const SHADES: [[u8; 3]; 5] = [[0x1E, 0x52, 0x33], [0x2E, 0x6B, 0x45], [0x3F, 0x8A, 0x5A], [0x6B, 0xAF, 0x7F], [0xA7, 0xD3, 0xB0]];

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

fn main() {
    let mut p = Polychrome::open().expect("open light controller");
    p.pipeline = std::env::args().any(|a| a == "--pipeline");
    println!("Pipelined frames: {}", p.pipeline);
    let z = p.zone(ZONE).expect("ADDR_LED3 present").clone();
    let swap = p.rg_swap().unwrap_or(0);
    println!("Found {} with {} LEDs; mode {:#04x} speed {:#04x}, swap mask {swap:#04x}", z.name, z.leds, z.mode, z.speed);

    println!("1) Static green, run by the board, 5 s");
    let t = Instant::now();
    p.set_mode(z.index, HwMode::Static, SHADES[1], 0).expect("static");
    println!("   one-off write took {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    std::thread::sleep(Duration::from_secs(5));

    println!("2) Multi-green pulse streamed from the PC, 15 s");
    let cpu0 = cpu_secs();
    let start = Instant::now();
    let (mut frames, mut busy, mut worst) = (0u32, Duration::ZERO, Duration::ZERO);
    let period = Duration::from_millis(33);
    while start.elapsed() < Duration::from_secs(15) {
        let f0 = Instant::now();
        let s = start.elapsed().as_secs_f32();
        let frame: Vec<[u8; 3]> = (0..z.leds)
            .map(|i| {
                // Each LED drifts through the shades; brightness breathes over 3 s.
                let pos = (s * 0.5 + i as f32 / z.leds as f32 * 2.0).rem_euclid(5.0);
                let a = SHADES[pos as usize % 5];
                let b = SHADES[(pos as usize + 1) % 5];
                let c = mix(a, b, pos.fract());
                let k = 0.35 + 0.65 * (0.5 - 0.5 * (s * std::f32::consts::TAU / 3.0).cos());
                c.map(|v| (v as f32 * k) as u8)
            })
            .collect();
        if let Err(e) = p.show(z.index, &frame) {
            println!("   frame failed: {e}");
            break;
        }
        let spent = f0.elapsed();
        frames += 1;
        busy += spent;
        worst = worst.max(spent);
        if spent < period {
            std::thread::sleep(period - spent);
        }
    }
    let wall = start.elapsed().as_secs_f64();
    let cpu = cpu_secs() - cpu0;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    println!(
        "   {frames} frames in {wall:.1} s = {:.1} fps; frame send avg {:.1} ms, worst {:.1} ms; CPU {:.2}% of one core ({:.3}% of the PC)",
        frames as f64 / wall,
        busy.as_secs_f64() * 1000.0 / frames.max(1) as f64,
        worst.as_secs_f64() * 1000.0,
        cpu / wall * 100.0,
        cpu / wall * 100.0 / cores
    );

    println!("3) Putting {} back as it was", z.name);
    let orig = [z.color[0], z.color[1], z.color[2]];
    p.set_mode(z.index, mode_from(z.mode), orig, z.speed).expect("restore mode");
    p.set_rg_swap(swap).expect("restore swap");
    let after = Polychrome::open().expect("reopen");
    let a = after.zone(ZONE).unwrap();
    println!("   now mode {:#04x} speed {:#04x} colour #{:02X}{:02X}{:02X} (was {:#04x} {:#04x})", a.mode, a.speed, a.color[0], a.color[1], a.color[2], z.mode, z.speed);
}

fn mode_from(m: u8) -> HwMode {
    match m {
        0x00 => HwMode::Off,
        0x01 => HwMode::Static,
        0x02 => HwMode::Breathing,
        0x03 => HwMode::Strobe,
        0x04 => HwMode::Spectrum,
        0x05 => HwMode::Random,
        0x07 => HwMode::Wave,
        _ => HwMode::Rainbow,
    }
}

fn cpu_secs() -> f64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let z = || FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut a, mut b, mut k, mut u) = (z(), z(), z(), z());
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    t(k) + t(u)
}
