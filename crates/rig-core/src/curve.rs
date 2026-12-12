//! Fan curves: temperature (°C) in, fan duty (%) out.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    /// Temperature in °C.
    pub temp: f32,
    /// Fan duty in percent, 0–100.
    pub duty: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub points: Vec<CurvePoint>,
}

impl Curve {
    pub fn new(points: &[(f32, f32)]) -> Self {
        let mut c = Curve {
            points: points.iter().map(|&(temp, duty)| CurvePoint { temp, duty }).collect(),
        };
        c.normalise();
        c
    }

    /// Sort by temperature and clamp duties to 0–100 so evaluation can assume a tidy curve.
    pub fn normalise(&mut self) {
        self.points.retain(|p| p.temp.is_finite() && p.duty.is_finite());
        for p in &mut self.points {
            p.duty = p.duty.clamp(0.0, 100.0);
        }
        self.points.sort_by(|a, b| a.temp.total_cmp(&b.temp));
    }

    /// Duty for a temperature: flat before the first point, flat after the last,
    /// straight lines in between. An empty curve means full speed (fail safe).
    pub fn duty_at(&self, temp: f32) -> f32 {
        let pts = &self.points;
        if pts.is_empty() || !temp.is_finite() {
            return 100.0;
        }
        if temp <= pts[0].temp {
            return pts[0].duty;
        }
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if temp <= b.temp {
                let span = b.temp - a.temp;
                if span <= f32::EPSILON {
                    return b.duty;
                }
                return a.duty + (b.duty - a.duty) * (temp - a.temp) / span;
            }
        }
        pts[pts.len() - 1].duty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu_curve() -> Curve {
        Curve::new(&[(30.0, 25.0), (50.0, 35.0), (65.0, 58.0), (75.0, 75.0), (85.0, 100.0)])
    }

    #[test]
    fn flat_below_first_point() {
        assert_eq!(cpu_curve().duty_at(10.0), 25.0);
    }

    #[test]
    fn flat_above_last_point() {
        assert_eq!(cpu_curve().duty_at(95.0), 100.0);
    }

    #[test]
    fn interpolates_between_points() {
        let d = cpu_curve().duty_at(40.0);
        assert!((d - 30.0).abs() < 1e-4, "{d}");
    }

    #[test]
    fn unsorted_input_is_sorted() {
        let c = Curve::new(&[(80.0, 100.0), (30.0, 20.0)]);
        assert_eq!(c.points[0].temp, 30.0);
        assert!((c.duty_at(55.0) - 60.0).abs() < 1e-4);
    }

    #[test]
    fn empty_or_nan_is_full_speed() {
        assert_eq!(Curve { points: vec![] }.duty_at(40.0), 100.0);
        assert_eq!(cpu_curve().duty_at(f32::NAN), 100.0);
    }

    #[test]
    fn duties_are_clamped() {
        let c = Curve::new(&[(20.0, -10.0), (90.0, 150.0)]);
        assert_eq!(c.duty_at(0.0), 0.0);
        assert_eq!(c.duty_at(100.0), 100.0);
    }
}
