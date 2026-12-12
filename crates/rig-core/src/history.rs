//! Sensor history, kept cheap: the last 10 minutes at one point per second in memory
//! (a fixed ring, nothing written to disk), plus one summary row per hour (average, low,
//! high) that the service appends to a small file and keeps for 30 days.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Seconds of per-second history kept in memory.
pub const RECENT_SECS: usize = 600;
/// Hourly rows kept (30 days).
pub const HOURS_KEPT: usize = 24 * 30;

/// One second of readings. Fan values follow the order of the config's channels.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Unix time, seconds.
    pub t: u64,
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub board: Option<f32>,
    pub fan_rpm: Vec<Option<f32>>,
    pub fan_duty: Vec<f32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Stat {
    pub avg: f32,
    pub min: f32,
    pub max: f32,
}

/// Summary of one clock hour.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    /// Unix time of the hour's start.
    pub t: u64,
    pub cpu: Option<Stat>,
    pub gpu: Option<Stat>,
    pub board: Option<Stat>,
    pub fan_rpm: Vec<Option<Stat>>,
    /// Seconds of data the hour is built from (under 3600 if the PC was off part of it).
    pub samples: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Acc {
    sum: f64,
    n: u32,
    min: f32,
    max: f32,
}

impl Acc {
    fn add(&mut self, v: Option<f32>) {
        let Some(v) = v else { return };
        if self.n == 0 {
            self.min = v;
            self.max = v;
        }
        self.sum += v as f64;
        self.n += 1;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
    }
    fn stat(&self) -> Option<Stat> {
        (self.n > 0).then(|| Stat { avg: (self.sum / self.n as f64) as f32, min: self.min, max: self.max })
    }
}

#[derive(Debug, Default)]
pub struct History {
    recent: VecDeque<Point>,
    hours: VecDeque<Hour>,
    hour_start: u64,
    cpu: Acc,
    gpu: Acc,
    board: Acc,
    fans: Vec<Acc>,
    samples: u32,
}

impl History {
    pub fn new(saved_hours: Vec<Hour>) -> Self {
        let mut hours: VecDeque<Hour> = saved_hours.into();
        while hours.len() > HOURS_KEPT {
            hours.pop_front();
        }
        History { recent: VecDeque::with_capacity(RECENT_SECS + 1), hours, ..Default::default() }
    }

    /// Add one second of readings. Returns the finished hour when the clock hour turns,
    /// for the caller to save.
    pub fn push(&mut self, p: Point) -> Option<Hour> {
        let hour = p.t - p.t % 3600;
        let finished = if self.samples > 0 && hour != self.hour_start { self.close_hour() } else { None };
        if self.samples == 0 {
            self.hour_start = hour;
        }
        self.cpu.add(p.cpu);
        self.gpu.add(p.gpu);
        self.board.add(p.board);
        if self.fans.len() < p.fan_rpm.len() {
            self.fans.resize(p.fan_rpm.len(), Acc::default());
        }
        for (a, v) in self.fans.iter_mut().zip(&p.fan_rpm) {
            a.add(*v);
        }
        self.samples += 1;
        self.recent.push_back(p);
        while self.recent.len() > RECENT_SECS {
            self.recent.pop_front();
        }
        finished
    }

    fn close_hour(&mut self) -> Option<Hour> {
        let h = Hour {
            t: self.hour_start,
            cpu: self.cpu.stat(),
            gpu: self.gpu.stat(),
            board: self.board.stat(),
            fan_rpm: self.fans.iter().map(Acc::stat).collect(),
            samples: self.samples,
        };
        self.cpu = Acc::default();
        self.gpu = Acc::default();
        self.board = Acc::default();
        self.fans.clear();
        self.samples = 0;
        self.hours.push_back(h.clone());
        while self.hours.len() > HOURS_KEPT {
            self.hours.pop_front();
        }
        Some(h)
    }

    /// The hour in progress, summarised so far (not saved yet).
    pub fn current_hour(&self) -> Option<Hour> {
        (self.samples > 0).then(|| Hour {
            t: self.hour_start,
            cpu: self.cpu.stat(),
            gpu: self.gpu.stat(),
            board: self.board.stat(),
            fan_rpm: self.fans.iter().map(Acc::stat).collect(),
            samples: self.samples,
        })
    }

    pub fn recent(&self) -> impl Iterator<Item = &Point> {
        self.recent.iter()
    }

    pub fn hours(&self) -> impl Iterator<Item = &Hour> {
        self.hours.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(t: u64, cpu: f32) -> Point {
        Point { t, cpu: Some(cpu), gpu: None, board: Some(30.0), fan_rpm: vec![Some(1000.0), None], fan_duty: vec![40.0, 0.0] }
    }

    #[test]
    fn recent_is_capped_at_ten_minutes() {
        let mut h = History::new(vec![]);
        for t in 0..2000 {
            h.push(pt(t, 50.0));
        }
        assert_eq!(h.recent().count(), RECENT_SECS);
        assert_eq!(h.recent().next().unwrap().t, 2000 - RECENT_SECS as u64);
    }

    #[test]
    fn hour_summary_on_rollover() {
        let mut h = History::new(vec![]);
        assert!(h.push(pt(3600 * 10 + 5, 40.0)).is_none());
        assert!(h.push(pt(3600 * 10 + 6, 60.0)).is_none());
        let done = h.push(pt(3600 * 11, 70.0)).expect("hour closed");
        assert_eq!(done.t, 3600 * 10);
        assert_eq!(done.samples, 2);
        assert_eq!(done.cpu, Some(Stat { avg: 50.0, min: 40.0, max: 60.0 }));
        assert_eq!(done.gpu, None);
        assert_eq!(done.fan_rpm, vec![Some(Stat { avg: 1000.0, min: 1000.0, max: 1000.0 }), None]);
        assert_eq!(h.current_hour().unwrap().samples, 1);
        assert_eq!(h.hours().count(), 1);
    }

    #[test]
    fn keeps_thirty_days() {
        let saved: Vec<Hour> = (0..HOURS_KEPT as u64 + 50).map(|i| Hour { t: i * 3600, ..Default::default() }).collect();
        let h = History::new(saved);
        assert_eq!(h.hours().count(), HOURS_KEPT);
        assert_eq!(h.hours().next().unwrap().t, 50 * 3600);
    }
}
