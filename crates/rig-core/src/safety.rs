//! Safety rules. These sit between the fan curves and the hardware and can only
//! ever make fans spin *faster* or hand control back to the BIOS, never slower.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetyRules {
    /// No controlled fan ever runs below this duty (%).
    pub min_duty: f32,
    /// At or above this CPU or GPU temperature (°C), every fan goes to 100%.
    pub panic_temp: f32,
    /// Panic mode ends only once temps fall this far below `panic_temp`.
    pub panic_hysteresis: f32,
    /// Largest duty drop per control tick (%), so fans ease down instead of
    /// dropping off a cliff. Rises are never limited.
    pub max_drop_per_tick: f32,
    /// After this many consecutive failed sensor reads, hand fans back to the BIOS.
    pub max_sensor_failures: u32,
}

impl Default for SafetyRules {
    fn default() -> Self {
        Self {
            min_duty: 20.0,
            panic_temp: 85.0,
            panic_hysteresis: 5.0,
            max_drop_per_tick: 5.0,
            max_sensor_failures: 3,
        }
    }
}

/// What the service should do with a fan channel this tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
    /// Drive the fan at this duty (%).
    Set(f32),
    /// Stop managing the fan and restore the BIOS's own control.
    HandBackToBios,
}

/// Per-channel state the safety layer keeps between ticks.
#[derive(Debug, Default, Clone)]
pub struct SafetyState {
    pub panic: bool,
    pub last_duty: Option<f32>,
    pub sensor_failures: u32,
}

impl SafetyRules {
    /// Turn a curve's wish into what is actually applied.
    ///
    /// * `requested` is the curve's duty, or `None` if its temperature source couldn't be read.
    /// * `hottest` is the hottest of the CPU and GPU readings this tick, if any were read.
    pub fn apply(&self, st: &mut SafetyState, requested: Option<f32>, hottest: Option<f32>) -> Decision {
        // Panic latch with hysteresis.
        if let Some(t) = hottest {
            if t >= self.panic_temp {
                st.panic = true;
            } else if t <= self.panic_temp - self.panic_hysteresis {
                st.panic = false;
            }
        }

        let requested = match requested {
            Some(d) if d.is_finite() => {
                st.sensor_failures = 0;
                d
            }
            _ => {
                st.sensor_failures += 1;
                if st.sensor_failures >= self.max_sensor_failures {
                    st.last_duty = None;
                    return Decision::HandBackToBios;
                }
                // Briefly blind: run full speed until the sensor comes back.
                100.0
            }
        };

        let mut duty = if st.panic { 100.0 } else { requested.clamp(self.min_duty, 100.0) };

        if let Some(prev) = st.last_duty {
            if duty < prev - self.max_drop_per_tick {
                duty = prev - self.max_drop_per_tick;
            }
        }
        st.last_duty = Some(duty);
        Decision::Set(duty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_minimum() {
        let r = SafetyRules::default();
        let mut s = SafetyState::default();
        assert_eq!(r.apply(&mut s, Some(5.0), Some(40.0)), Decision::Set(20.0));
    }

    #[test]
    fn panic_forces_full_speed_and_latches() {
        let r = SafetyRules::default();
        let mut s = SafetyState::default();
        assert_eq!(r.apply(&mut s, Some(30.0), Some(86.0)), Decision::Set(100.0));
        // Still hot-ish (inside hysteresis): stays at 100.
        assert_eq!(r.apply(&mut s, Some(30.0), Some(82.0)), Decision::Set(100.0));
        // Cooled below 80: panic ends, eases down 5% per tick.
        assert_eq!(r.apply(&mut s, Some(30.0), Some(70.0)), Decision::Set(95.0));
        assert!(!s.panic);
    }

    #[test]
    fn rises_are_immediate_drops_are_eased() {
        let r = SafetyRules::default();
        let mut s = SafetyState::default();
        r.apply(&mut s, Some(30.0), Some(50.0));
        assert_eq!(r.apply(&mut s, Some(90.0), Some(70.0)), Decision::Set(90.0));
        assert_eq!(r.apply(&mut s, Some(30.0), Some(50.0)), Decision::Set(85.0));
    }

    #[test]
    fn lost_sensor_goes_full_then_hands_back() {
        let r = SafetyRules::default();
        let mut s = SafetyState::default();
        assert_eq!(r.apply(&mut s, None, None), Decision::Set(100.0));
        assert_eq!(r.apply(&mut s, None, None), Decision::Set(100.0));
        assert_eq!(r.apply(&mut s, None, None), Decision::HandBackToBios);
    }

    #[test]
    fn sensor_recovery_resets_failures() {
        let r = SafetyRules::default();
        let mut s = SafetyState::default();
        r.apply(&mut s, None, None);
        r.apply(&mut s, Some(40.0), Some(50.0));
        assert_eq!(s.sensor_failures, 0);
    }
}
