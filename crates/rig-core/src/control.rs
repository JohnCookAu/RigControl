//! One control tick: temperatures in, a decision per fan channel out.
//! Pure logic, so it's tested without hardware.

use crate::config::{Config, TempSource};
use crate::safety::{Decision, SafetyState};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Readings {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub board: Option<f32>,
}

impl Readings {
    fn source(&self, s: TempSource) -> Option<f32> {
        match s {
            TempSource::Cpu => self.cpu,
            TempSource::Gpu => self.gpu,
            TempSource::Board => self.board,
            TempSource::HottestCpuGpu => self.hottest(),
        }
    }

    /// Hottest of CPU and GPU; what the panic rule watches.
    pub fn hottest(&self) -> Option<f32> {
        match (self.cpu, self.gpu) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelDecision {
    pub channel: String,
    pub chip_index: u8,
    /// What the curve asked for before safety rules, if its temperature was readable.
    pub curve_duty: Option<f32>,
    pub decision: Decision,
}

#[derive(Debug, Default)]
pub struct Controller {
    states: HashMap<String, SafetyState>,
}

impl Controller {
    pub fn tick(&mut self, cfg: &Config, r: &Readings) -> Vec<ChannelDecision> {
        let profile = cfg.profile(&cfg.active_profile);
        let hottest = r.hottest();
        let mut out = Vec::new();
        for ch in &cfg.channels {
            let setting = profile.and_then(|p| p.fans.iter().find(|f| f.channel == ch.id));
            let Some(setting) = setting.filter(|_| ch.enabled) else {
                // Hidden, or the profile doesn't mention it: the BIOS keeps it.
                self.states.remove(&ch.id);
                out.push(ChannelDecision {
                    channel: ch.id.clone(),
                    chip_index: ch.chip_index,
                    curve_duty: None,
                    decision: Decision::HandBackToBios,
                });
                continue;
            };
            let curve_duty = r.source(setting.source).map(|t| setting.curve.duty_at(t));
            let st = self.states.entry(ch.id.clone()).or_default();
            let decision = cfg.safety.apply(st, curve_duty, hottest);
            out.push(ChannelDecision { channel: ch.id.clone(), chip_index: ch.chip_index, curve_duty, decision });
        }
        out
    }

    pub fn in_panic(&self) -> bool {
        self.states.values().any(|s| s.panic)
    }

    /// Forget easing/panic history, e.g. after a pause.
    pub fn reset(&mut self) {
        self.states.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn readings(cpu: f32) -> Readings {
        Readings { cpu: Some(cpu), gpu: None, board: Some(36.0) }
    }

    #[test]
    fn balanced_profile_follows_curves() {
        let cfg = Config::default();
        let mut c = Controller::default();
        let d = c.tick(&cfg, &readings(62.0));
        assert_eq!(d.len(), 3);
        // Balanced CPU curve at 62 °C ≈ 53.4 %.
        match d[0].decision {
            Decision::Set(x) => assert!((x - 53.4).abs() < 0.1, "{x}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(d[2].chip_index, 4);
    }

    #[test]
    fn hottest_uses_cpu_when_gpu_missing() {
        let cfg = Config::default();
        let mut c = Controller::default();
        let d = c.tick(&cfg, &readings(70.0));
        // Case channel follows HottestCpuGpu; with no GPU reading it still gets a duty.
        assert!(matches!(d[2].decision, Decision::Set(_)));
    }

    #[test]
    fn disabled_channel_goes_to_bios() {
        let mut cfg = Config::default();
        cfg.channels[2].enabled = false;
        let mut c = Controller::default();
        let d = c.tick(&cfg, &readings(50.0));
        assert_eq!(d[2].decision, Decision::HandBackToBios);
    }

    #[test]
    fn panic_hits_every_channel() {
        let cfg = Config::default();
        let mut c = Controller::default();
        let d = c.tick(&cfg, &readings(90.0));
        assert!(d.iter().all(|x| x.decision == Decision::Set(100.0)));
        assert!(c.in_panic());
    }

    #[test]
    fn no_temperatures_eventually_hands_back() {
        let cfg = Config::default();
        let mut c = Controller::default();
        let none = Readings::default();
        c.tick(&cfg, &none);
        c.tick(&cfg, &none);
        let d = c.tick(&cfg, &none);
        assert!(d.iter().all(|x| x.decision == Decision::HandBackToBios));
    }
}
