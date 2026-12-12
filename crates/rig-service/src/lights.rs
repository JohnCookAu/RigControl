//! Lighting thread: shows the active profile's lighting on the board's ARGB headers.
//!
//! Board-run effects (static, breathing, rainbow, off) are one write and then cost the PC
//! nothing; this thread just checks once a second whether anything changed. Only the
//! multi-shade pulse is streamed, at 12.5 frames a second.

use crate::paths::{local_now, log};
use crate::worker::SharedRef;
use rig_core::config::Lighting;
use rig_core::lighting::{plan, BoardEffect, Plan, Pulse, FRAME_MS};
use rig_hw::amd_gpu::AmdGpu;
use rig_hw::polychrome::{HwMode, Polychrome};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHECK_EVERY: Duration = Duration::from_secs(1);
const REPORT_EVERY: Duration = Duration::from_secs(600);

fn hw_mode(e: BoardEffect) -> HwMode {
    match e {
        BoardEffect::Off => HwMode::Off,
        BoardEffect::Static => HwMode::Static,
        BoardEffect::Breathing => HwMode::Breathing,
        BoardEffect::Wave => HwMode::Wave,
        BoardEffect::Rainbow => HwMode::Rainbow,
    }
}

/// What the app shows for the lights.
fn describe(l: &Lighting, p: Plan, night: bool) -> String {
    match p {
        Plan::Stream => format!("{} pulse", l.palette),
        Plan::Board { effect: BoardEffect::Off, .. } if night => "Off (night schedule)".into(),
        Plan::Board { effect, .. } => format!("{effect:?} (run by the board)"),
    }
}

struct Stats {
    since: Instant,
    frames: u32,
    busy: Duration,
    worst: Duration,
}

impl Stats {
    fn new() -> Self {
        Stats { since: Instant::now(), frames: 0, busy: Duration::ZERO, worst: Duration::ZERO }
    }
    fn report(&self) {
        if self.frames > 0 {
            let wall = self.since.elapsed().as_secs_f64();
            log(format!(
                "Lights: {} frames in {:.0} s ({:.1} fps), send avg {:.1} ms, worst {:.1} ms",
                self.frames,
                wall,
                self.frames as f64 / wall,
                self.busy.as_secs_f64() * 1000.0 / self.frames as f64,
                self.worst.as_secs_f64() * 1000.0
            ));
        }
    }
}

pub fn run(shared: SharedRef, stop: Arc<AtomicBool>) {
    let started = Instant::now();
    let mut dev: Option<Polychrome> = None;
    let mut dev_retry = Instant::now();
    let mut gpu_next: Option<Instant> = Some(Instant::now());
    let mut last_error: Option<String> = None;
    let mut lighting: Option<Lighting> = None;
    let mut pulse: Option<Pulse> = None;
    let mut zones: Vec<(u8, usize)> = Vec::new();
    let mut frames: Vec<Vec<[u8; 3]>> = Vec::new();
    let mut applied: Option<Plan> = None;
    let mut next_check = Instant::now();
    let mut stats = Stats::new();
    let note = |msg: String, last: &mut Option<String>| {
        if last.as_deref() != Some(msg.as_str()) {
            log(&msg);
        }
        *last = Some(msg);
    };

    while !stop.load(Ordering::Relaxed) {
        let tick = Instant::now();

        if tick >= next_check {
            next_check = tick + CHECK_EVERY;
            let (want, zone_cfg, gpu_follow, forced_off) = {
                let s = shared.lock().unwrap();
                let c = &s.config;
                (c.profile(&c.active_profile).map(|p| p.lighting.clone()), c.zones.clone(), c.gpu_follows_cable, c.lights_off)
            };

            // Graphics card: follow the ARGB cable (checked at start; retried if it failed).
            if gpu_follow && gpu_next.is_some_and(|at| tick >= at) {
                gpu_next = match AmdGpu::open(None).and_then(|g| g.sapphire_follow_cable()) {
                    Ok(Some(true)) => {
                        log("Graphics card lights switched to follow the ARGB cable");
                        None
                    }
                    Ok(_) => None,
                    Err(e) => {
                        log(format!("Couldn't check the graphics card's lights ({e}); will retry"));
                        Some(tick + Duration::from_secs(60))
                    }
                };
            }

            if dev.is_none() && tick >= dev_retry {
                match Polychrome::open() {
                    Ok(mut p) => {
                        p.pipeline = true;
                        // The board only shows a frame once the whole stream has arrived;
                        // cutting it short after the last lit LED leaves the lights dark.
                        p.full_frames = true;
                        log(format!("Light controller ready ({})", p.zones.iter().map(|z| z.name).collect::<Vec<_>>().join(", ")));
                        dev = Some(p);
                        applied = None;
                        last_error = None;
                    }
                    Err(e) => {
                        note(format!("Light controller unavailable: {e}"), &mut last_error);
                        dev_retry = tick + Duration::from_secs(10);
                    }
                }
            }

            let mut lost = false;
            if let (Some(p), Some(l)) = (dev.as_mut(), want) {
                let new_zones: Vec<(u8, usize)> = zone_cfg
                    .iter()
                    .filter_map(|z| match p.zone(&z.header) {
                        Some(hz) => Some((hz.index, z.led_count.map_or(hz.leds, |n| n as usize).min(rig_hw::polychrome::ADDRESSABLE_MAX))),
                        None => {
                            log(format!("Lighting header {} ('{}') isn't on the board; skipped", z.header, z.name));
                            None
                        }
                    })
                    .collect();
                let (weekday, minute, _) = local_now();
                let night = l.schedule.as_ref().is_some_and(|s| s.lights_off_at(weekday, minute));
                let want_plan = plan(&l, night || forced_off);
                let changed = lighting.as_ref() != Some(&l) || new_zones != zones || applied != Some(want_plan);
                if changed {
                    if lighting.as_ref() != Some(&l) {
                        pulse = Some(Pulse::new(&l));
                    }
                    zones = new_zones;
                    frames = zones.iter().map(|&(_, n)| vec![[0; 3]; n]).collect();
                    let result = match want_plan {
                        Plan::Board { effect, rgb, speed } => zones.iter().try_for_each(|&(z, _)| p.set_mode(z, hw_mode(effect), rgb, speed)),
                        Plan::Stream => Ok(()),
                    };
                    match result {
                        Ok(()) => {
                            let what = if forced_off { "Off (switched off)".to_string() } else { describe(&l, want_plan, night) };
                            log(format!("Lights: {what}"));
                            shared.lock().unwrap().status.lights = what;
                            applied = Some(want_plan);
                            lighting = Some(l);
                        }
                        Err(e) => {
                            note(format!("Couldn't set the lights: {e}"), &mut last_error);
                            lost = true;
                        }
                    }
                }
            }

            if lost {
                dev = None;
                applied = None;
                dev_retry = tick + Duration::from_secs(5);
            }

            if stats.since.elapsed() >= REPORT_EVERY {
                stats.report();
                stats = Stats::new();
            }
        }

        // Stream one frame of the pulse.
        if applied == Some(Plan::Stream) {
            if let (Some(p), Some(pulse)) = (dev.as_mut(), pulse.as_ref()) {
                let t = started.elapsed().as_secs_f32();
                for f in frames.iter_mut() {
                    pulse.frame(t, f);
                }
                let parts: Vec<(u8, &[[u8; 3]])> = zones.iter().zip(&frames).map(|(&(z, _), f)| (z, f.as_slice())).collect();
                let f0 = Instant::now();
                let failed = p.show_many(&parts).err();
                let spent = f0.elapsed();
                stats.frames += 1;
                stats.busy += spent;
                stats.worst = stats.worst.max(spent);
                if let Some(e) = failed {
                    note(format!("Light stream failed: {e}; reconnecting"), &mut last_error);
                    dev = None;
                    applied = None;
                    dev_retry = Instant::now() + Duration::from_secs(5);
                }
            }
        }

        let period = if applied == Some(Plan::Stream) { Duration::from_millis(FRAME_MS) } else { Duration::from_millis(100) };
        std::thread::sleep(period.saturating_sub(tick.elapsed()));
    }

    stats.report();
    // Streaming stops with us; leave the board showing one calm, still green by itself
    // (the board's own breathing is fast and fades to black).
    if let (Some(p), Some(l), Some(Plan::Stream)) = (dev.as_mut(), lighting.as_ref(), applied) {
        let mut one = l.clone();
        one.effect = rig_core::config::Effect::Static;
        one.colors = l.colors.get(l.colors.len() / 2).cloned().into_iter().collect();
        if let Plan::Board { effect, rgb, speed } = plan(&one, false) {
            for &(z, _) in &zones {
                let _ = p.set_mode(z, hw_mode(effect), rgb, speed);
            }
            log("Lights left a still green on the board");
        }
    }
}
