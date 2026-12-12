//! What the lights should show. Pure logic, no hardware: the service turns a [`Plan`]
//! into board commands.
//!
//! Cost rule: anything the board can run by itself (static, breathing, rainbow, off) is
//! sent once and then costs the PC nothing. Only effects the board can't do, like the
//! multi-shade Forest pulse, are computed here and streamed frame by frame.

use crate::config::{parse_hex, Effect, Lighting};

/// Time between streamed frames. The pulse is slow (20–40 s loops), so 6 frames a second
/// moves brightness by well under 1 % per frame, which looks smooth, at half the USB
/// traffic of 12.5 fps.
pub const FRAME_MS: u64 = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardEffect {
    Off,
    Static,
    Breathing,
    Wave,
    Rainbow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// The board runs it by itself: one write, then no work for the PC.
    /// `speed` is the board's scale: 0 fastest, 255 slowest.
    Board { effect: BoardEffect, rgb: [u8; 3], speed: u8 },
    /// Frames computed by [`Pulse`] and streamed.
    Stream,
}

fn colors(l: &Lighting) -> Vec<[u8; 3]> {
    let v: Vec<[u8; 3]> = l.colors.iter().filter_map(|c| parse_hex(c)).map(|(r, g, b)| [r, g, b]).collect();
    if v.is_empty() {
        vec![[0, 0xC8, 0x28]]
    } else {
        v
    }
}

fn scale(c: [u8; 3], k: f32) -> [u8; 3] {
    c.map(|v| (v as f32 * k).round().clamp(0.0, 255.0) as u8)
}

/// App speed 1 (very slow) – 10 (fast) → board speed (0 fastest, 255 slowest).
pub fn board_speed(speed: u8) -> u8 {
    let s = speed.clamp(1, 10) as u32;
    (0xF0 - (s - 1) * 0xD0 / 9) as u8
}

/// Decide what to show. `night` = the profile's night schedule says lights off now.
pub fn plan(l: &Lighting, night: bool) -> Plan {
    let off = Plan::Board { effect: BoardEffect::Off, rgb: [0, 0, 0], speed: 0 };
    if night || l.brightness == 0 || l.effect == Effect::Off {
        return off;
    }
    let k = l.brightness.min(100) as f32 / 100.0;
    let cols = colors(l);
    let first = scale(cols[0], k);
    let speed = board_speed(l.speed);
    let board = |effect| Plan::Board { effect, rgb: first, speed };
    match l.effect {
        // Streamed even for one colour: the board's own breathing is fast and fades to
        // black, which is the opposite of the slow, subtle pulse wanted here.
        Effect::Pulse => Plan::Stream,
        Effect::Breathing => board(BoardEffect::Breathing),
        Effect::Static => Plan::Board { effect: BoardEffect::Static, rgb: first, speed: 0 },
        Effect::Wave => board(BoardEffect::Wave),
        Effect::Rainbow => Plan::Board { effect: BoardEffect::Rainbow, rgb: [0, 0, 0], speed },
        Effect::Off => off,
    }
}

/// The Forest pulse: every LED drifts slowly through the palette (neighbours a little
/// apart, so each fan shows several shades), while the whole set gently breathes.
pub struct Pulse {
    colors: Vec<[u8; 3]>,
    brightness: f32,
    /// Seconds for one breath: 40 s at speed 1, 20 s at speed 10.
    breath: f32,
    /// Palette colours travelled per second: one trip through the palette every two breaths.
    drift: f32,
}

/// Lowest point of a breath, as a share of full brightness. High, so it's a soft swell
/// rather than a flash, and the fans never go dark.
const BREATH_FLOOR: f32 = 0.55;
/// Palette steps between neighbouring LEDs.
const LED_SPREAD: f32 = 1.0 / 6.0;

impl Pulse {
    pub fn new(l: &Lighting) -> Self {
        let s = l.speed.clamp(1, 10) as f32;
        let colors = colors(l);
        let breath = 40.0 - (s - 1.0) * 20.0 / 9.0;
        Pulse { drift: colors.len() as f32 / (2.0 * breath), colors, brightness: l.brightness.min(100) as f32 / 100.0, breath }
    }

    /// Fill `out` with the frame at `t` seconds. Allocation-free.
    pub fn frame(&self, t: f32, out: &mut [[u8; 3]]) {
        let n = self.colors.len() as f32;
        let wave = 0.5 - 0.5 * (t * std::f32::consts::TAU / self.breath).cos();
        let k = self.brightness * (BREATH_FLOOR + (1.0 - BREATH_FLOOR) * wave);
        for (i, px) in out.iter_mut().enumerate() {
            let pos = (t * self.drift + i as f32 * LED_SPREAD).rem_euclid(n);
            let a = self.colors[pos as usize % self.colors.len()];
            let b = self.colors[(pos as usize + 1) % self.colors.len()];
            let f = pos.fract();
            let mixed = [0, 1, 2].map(|c| a[c] as f32 + (b[c] as f32 - a[c] as f32) * f);
            *px = mixed.map(|v| (v * k).round().clamp(0.0, 255.0) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn forest() -> Lighting {
        Config::default().profiles[1].lighting.clone()
    }

    #[test]
    fn night_and_zero_brightness_mean_off() {
        let l = forest();
        assert!(matches!(plan(&l, true), Plan::Board { effect: BoardEffect::Off, .. }));
        let mut dim = l.clone();
        dim.brightness = 0;
        assert!(matches!(plan(&dim, false), Plan::Board { effect: BoardEffect::Off, .. }));
    }

    #[test]
    fn pulse_streams_breathing_is_board_run() {
        let mut l = forest();
        assert_eq!(plan(&l, false), Plan::Stream);
        l.effect = Effect::Breathing;
        assert!(matches!(plan(&l, false), Plan::Board { effect: BoardEffect::Breathing, .. }));
    }

    #[test]
    fn pulse_is_slow() {
        let mut l = forest();
        l.speed = 1;
        assert_eq!(Pulse::new(&l).breath, 40.0);
        l.speed = 10;
        assert_eq!(Pulse::new(&l).breath, 20.0);
    }

    #[test]
    fn brightness_scales_board_colour() {
        let mut l = forest();
        l.effect = Effect::Static;
        l.colors = vec!["#00FF00".into()];
        l.brightness = 50;
        assert_eq!(plan(&l, false), Plan::Board { effect: BoardEffect::Static, rgb: [0, 128, 0], speed: 0 });
    }

    #[test]
    fn speed_maps_slow_to_fast() {
        assert!(board_speed(1) > board_speed(10));
        assert_eq!(board_speed(0), board_speed(1));
    }

    #[test]
    fn pulse_stays_green_and_breathes() {
        let p = Pulse::new(&forest());
        let mut f = vec![[0u8; 3]; 80];
        let sum = |f: &[[u8; 3]]| f.iter().map(|c| c[1] as u32).sum::<u32>();
        p.frame(0.0, &mut f);
        let dim = sum(&f);
        for c in &f {
            assert!(c[1] >= c[0] && c[1] >= c[2], "not green: {c:?}");
        }
        p.frame(p.breath / 2.0, &mut f);
        assert!(sum(&f) * 10 > dim * 15, "should be brighter mid-breath");
    }
}
