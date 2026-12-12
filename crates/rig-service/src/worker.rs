//! The control loop: once a second, read temperatures and fans, run the curves through
//! the safety rules, drive the chip, and publish a status snapshot for clients.

use crate::bios_state::BiosState;
use crate::paths::{config_file, history_file, log};
use rig_core::history::{History, Hour, Point, HOURS_KEPT};
use rig_core::control::{Controller, Readings};
use rig_core::ipc::{ChannelStatus, Status};
use rig_core::safety::Decision;
use rig_core::Config;
use rig_hw::amd::AmdCpu;
use rig_hw::nct6799::Nct6799;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// NCT6799D temperature input that carries the motherboard sensor (SYSTIN).
const BOARD_SOURCE: u8 = 1;
/// Input the board's firmware feeds with the CPU temperature (via AMD SB-TSI);
/// used only if the direct Ryzen reading fails.
const CPU_FALLBACK_SOURCE: u8 = 8;

pub struct Shared {
    pub config: Config,
    pub status: Status,
    pub paused: bool,
    pub history: History,
}

/// Hourly summaries saved by earlier runs; trims the file to 30 days.
pub fn load_history() -> History {
    let path = history_file();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut hours: Vec<Hour> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    if hours.len() > HOURS_KEPT {
        hours.drain(..hours.len() - HOURS_KEPT);
        let body: String = hours.iter().filter_map(|h| serde_json::to_string(h).ok()).map(|l| l + "\n").collect();
        let _ = std::fs::write(&path, body);
    }
    History::new(hours)
}

fn save_hour(h: &Hour) {
    use std::io::Write;
    let Ok(line) = serde_json::to_string(h) else { return };
    let r = std::fs::OpenOptions::new().create(true).append(true).open(history_file()).and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = r {
        log(format!("Couldn't save the hourly sensor summary: {e}"));
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub type SharedRef = Arc<Mutex<Shared>>;

pub fn load_config() -> Config {
    let path = config_file();
    match Config::load(&path) {
        Ok(mut c) => {
            // Earlier Forest palettes had blue in them and showed as cyan on these LEDs.
            const OLD_FORESTS: [[&str; 5]; 2] = [
                ["#1E5233", "#2E6B45", "#3F8A5A", "#6BAF7F", "#A7D3B0"],
                ["#0A5A14", "#1E9628", "#00D21E", "#5AFF14", "#28B432"],
            ];
            let mut moved = false;
            for p in c.profiles.iter_mut().filter(|p| OLD_FORESTS.iter().any(|o| p.lighting.colors == o)) {
                p.lighting.colors = rig_core::config::FOREST.iter().map(|s| s.to_string()).collect();
                moved = true;
            }
            if moved {
                log("Updated the Forest palette to the new low-blue greens");
                if let Err(e) = c.save(&path) {
                    log(format!("Couldn't save the updated palette ({e}); using it for this run"));
                }
            }
            c
        }
        Err(e) => {
            if path.exists() {
                log(format!("Settings file problem ({e}); using defaults and keeping the old file as config.toml.bad"));
                let _ = std::fs::rename(&path, path.with_extension("toml.bad"));
            }
            let c = Config::default();
            if let Err(e) = c.save(&path) {
                log(format!("Couldn't write default settings: {e}"));
            }
            c
        }
    }
}

struct Hardware {
    chip: Nct6799,
    bios: BiosState,
}

fn open_hardware() -> Result<Hardware, String> {
    let mut chip = Nct6799::detect().map_err(|e| e.to_string())?;
    let bios = BiosState::recover(&mut chip);
    Ok(Hardware { chip, bios })
}

pub fn run(shared: SharedRef, stop: Arc<AtomicBool>) {
    let started = Instant::now();
    let cpu = match AmdCpu::open() {
        Ok(c) => Some(c),
        Err(e) => {
            log(format!("Ryzen temperature reader unavailable: {e}"));
            None
        }
    };
    let mut gpu: Option<rig_hw::amd_gpu::AmdGpu> = None;
    let mut gpu_retry = Instant::now();
    let mut gpu_error: Option<String> = None;
    let mut hw: Option<Hardware> = None;
    let mut controller = Controller::default();
    let mut last_error: Option<String> = None;
    let mut was_paused = false;
    let mut next_retry = Instant::now();
    let mut perf = Perf::new();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let (mut cost_at, mut cost_cpu, mut own_cpu_pct, mut own_mem_mb) = (Instant::now(), process_cpu_secs(), 0.0f32, process_mem_mb() as f32);

    while !stop.load(Ordering::Relaxed) {
        let tick = Instant::now();

        if hw.is_none() && Instant::now() >= next_retry {
            match open_hardware() {
                Ok(h) => {
                    log(format!("Fan chip ready (NCT6799D at {:#06x})", h.chip.base));
                    hw = Some(h);
                    last_error = None;
                }
                Err(e) => {
                    if last_error.as_deref() != Some(e.as_str()) {
                        log(format!("Fan chip unavailable: {e}"));
                    }
                    last_error = Some(e);
                    next_retry = Instant::now() + Duration::from_secs(10);
                }
            }
        }

        let (config, paused) = {
            let s = shared.lock().unwrap();
            (s.config.clone(), s.paused)
        };

        // Readings.
        let snapshot = hw.as_ref().map(|h| h.chip.snapshot());
        let snap = match snapshot {
            Some(Ok(s)) => Some(s),
            Some(Err(e)) => {
                let msg = format!("Fan chip read failed: {e}");
                if last_error.as_deref() != Some(msg.as_str()) {
                    log(&msg);
                }
                last_error = Some(msg);
                None
            }
            None => None,
        };
        let nct_temp = |src: u8| snap.as_ref().and_then(|s| s.temps.iter().find(|t| t.source == src).map(|t| t.celsius));
        let cpu_temp = cpu.as_ref().and_then(|c| c.temps().ok()).map(|t| t.tctl).or_else(|| nct_temp(CPU_FALLBACK_SOURCE));
        if gpu.is_none() && Instant::now() >= gpu_retry {
            match rig_hw::amd_gpu::AmdGpu::open(None) {
                Ok(g) => {
                    log(format!("GPU temperature from {}", g.info.name));
                    gpu = Some(g);
                }
                Err(e) => {
                    let msg = e.to_string();
                    if gpu_error.as_deref() != Some(msg.as_str()) {
                        log(format!("GPU temperature unavailable ({msg}); curves use the CPU only"));
                    }
                    gpu_error = Some(msg);
                    gpu_retry = Instant::now() + Duration::from_secs(30);
                }
            }
        }
        let gpu_temp = match gpu.as_ref().map(|g| g.temps()) {
            Some(Ok(t)) => t.for_curves(),
            Some(Err(e)) => {
                log(format!("GPU read failed ({e}); will reconnect"));
                gpu = None;
                gpu_retry = Instant::now() + Duration::from_secs(5);
                None
            }
            None => None,
        };
        let readings = Readings { cpu: cpu_temp, gpu: gpu_temp, board: nct_temp(BOARD_SOURCE) };

        // Decisions.
        if let Some(h) = hw.as_mut() {
            if paused {
                if !was_paused {
                    h.chip.release_all();
                    controller.reset();
                    log("Paused: all fans handed back to the BIOS");
                }
            } else {
                if was_paused {
                    log("Resumed");
                }
                for d in controller.tick(&config, &readings) {
                    let idx = d.chip_index as usize;
                    let r = match d.decision {
                        Decision::Set(duty) => h.chip.set_duty(idx, duty),
                        Decision::HandBackToBios => {
                            if h.chip.is_controlling(idx) {
                                log(format!("Handing '{}' back to the BIOS", d.channel));
                            }
                            h.chip.release(idx)
                        }
                    };
                    if let Err(e) = r {
                        let msg = format!("Couldn't set '{}': {e}", d.channel);
                        if last_error.as_deref() != Some(msg.as_str()) {
                            log(&msg);
                        }
                        last_error = Some(msg);
                    }
                }
            }
            h.bios.sync(&h.chip);
        }
        was_paused = paused;

        // Status for clients.
        let channels: Vec<ChannelStatus> = config
            .channels
            .iter()
            .map(|c| ChannelStatus {
                id: c.id.clone(),
                name: c.name.clone(),
                header: c.header.clone(),
                rpm: snap.as_ref().and_then(|s| s.fan_rpm[c.chip_index as usize]),
                duty: snap.as_ref().map_or(0.0, |s| s.fan_duty[c.chip_index as usize]),
                controlled: hw.as_ref().is_some_and(|h| h.chip.is_controlling(c.chip_index as usize)),
            })
            .collect();
        let point = Point {
            t: unix_now(),
            cpu: readings.cpu,
            gpu: readings.gpu,
            board: readings.board,
            fan_rpm: channels.iter().map(|c: &ChannelStatus| c.rpm).collect(),
            fan_duty: channels.iter().map(|c: &ChannelStatus| c.duty).collect(),
        };
        if cost_at.elapsed() >= Duration::from_secs(10) {
            let cpu = process_cpu_secs();
            own_cpu_pct = ((cpu - cost_cpu) / cost_at.elapsed().as_secs_f64() * 100.0 / cores) as f32;
            own_mem_mb = process_mem_mb() as f32;
            (cost_at, cost_cpu) = (Instant::now(), cpu);
        }
        let finished_hour = {
            let mut s = shared.lock().unwrap();
            let lights = std::mem::take(&mut s.status.lights);
            s.status = Status {
                lights,
                own_cpu_pct,
                own_mem_mb,
                profile: s.config.active_profile.clone(),
                paused,
                panic: controller.in_panic(),
                cpu_temp: readings.cpu,
                gpu_temp: readings.gpu,
                board_temp: readings.board,
                channels,
                error: last_error.clone(),
                uptime_secs: started.elapsed().as_secs(),
            };
            s.history.push(point)
        };
        if let Some(h) = finished_hour {
            save_hour(&h);
        }

        let spent = tick.elapsed();
        perf.record(spent);
        let period = Duration::from_secs(1);
        let mut left = period.saturating_sub(spent);
        while left > Duration::ZERO && !stop.load(Ordering::Relaxed) {
            let step = left.min(Duration::from_millis(100));
            std::thread::sleep(step);
            left = left.saturating_sub(step);
        }
    }

    perf.report();
    if let Some(mut h) = hw {
        h.chip.release_all();
        h.bios.sync(&h.chip);
        log("Stopped: all fans handed back to the BIOS");
    }
}

/// The service's own cost, logged every 10 minutes and at stop, so its impact on the
/// PC is measured rather than assumed.
struct Perf {
    since: Instant,
    cpu_at_start: f64,
    ticks: u32,
    total: Duration,
    max: Duration,
}

impl Perf {
    const EVERY: Duration = Duration::from_secs(600);

    fn new() -> Self {
        Perf { since: Instant::now(), cpu_at_start: process_cpu_secs(), ticks: 0, total: Duration::ZERO, max: Duration::ZERO }
    }

    fn record(&mut self, spent: Duration) {
        self.ticks += 1;
        self.total += spent;
        self.max = self.max.max(spent);
        if self.since.elapsed() >= Self::EVERY {
            self.report();
            *self = Perf::new();
        }
    }

    fn report(&self) {
        if self.ticks == 0 {
            return;
        }
        let wall = self.since.elapsed().as_secs_f64().max(0.001);
        let cpu = process_cpu_secs() - self.cpu_at_start;
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        log(format!(
            "Own cost: tick avg {:.2} ms, max {:.2} ms over {} ticks · CPU {:.3}% of one core ({:.4}% of the PC) · memory {:.1} MB",
            self.total.as_secs_f64() * 1000.0 / self.ticks as f64,
            self.max.as_secs_f64() * 1000.0,
            self.ticks,
            cpu / wall * 100.0,
            cpu / wall * 100.0 / cores,
            process_mem_mb()
        ));
    }
}

fn process_cpu_secs() -> f64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let z = || FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut a, mut b, mut k, mut u) = (z(), z(), z(), z());
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
    if ok == 0 {
        return 0.0;
    }
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7;
    t(k) + t(u)
}

fn process_mem_mb() -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok == 0 {
        return 0.0;
    }
    c.WorkingSetSize as f64 / 1_048_576.0
}
