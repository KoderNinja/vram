//! Statistical memory forecasting.
//!
//! * Fast and slow exponential moving averages of a signal (e.g. used fraction).
//! * Least-squares linear trend over a sliding window, extrapolated to a horizon.
//! * Online accuracy tracking: every forecast is scored when its target time
//!   arrives, alongside a naive "no change" baseline, so the model's value is
//!   measured rather than assumed.
//!
//! Forecasts are advisory and must never be the sole basis for actions.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct Ema {
    pub alpha: f64,
    pub value: Option<f64>,
}

impl Ema {
    pub fn new(alpha: f64) -> Self {
        Self { alpha, value: None }
    }
    pub fn update(&mut self, x: f64) -> f64 {
        let v = match self.value {
            None => x,
            Some(v) => v + self.alpha * (x - v),
        };
        self.value = Some(v);
        v
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct Accuracy {
    pub scored: u64,
    pub mae_model: f64,
    pub mae_naive: f64,
}

impl Accuracy {
    /// < 1.0 means the model beats the naive baseline.
    pub fn relative_error(&self) -> Option<f64> {
        (self.scored > 0 && self.mae_naive > 0.0).then(|| self.mae_model / self.mae_naive)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Forecast {
    pub horizon_s: f64,
    /// Estimated value at `now + horizon`, clamped to [lo, hi].
    pub predicted: f64,
    /// Slope in units per minute.
    pub trend_per_min: f64,
    pub ema_fast: f64,
    pub ema_slow: f64,
    pub window_points: usize,
    pub accuracy: Accuracy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pending {
    due_s: f64,
    predicted: f64,
    naive: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Predictor {
    window: VecDeque<(f64, f64)>,
    max_points: usize,
    pub horizon_s: f64,
    fast: Ema,
    slow: Ema,
    pending: VecDeque<Pending>,
    acc: Accuracy,
    lo: f64,
    hi: f64,
}

impl Predictor {
    /// `max_points` samples in the regression window; forecasts `horizon_s` ahead;
    /// output clamped to `[lo, hi]`.
    pub fn new(max_points: usize, horizon_s: f64, lo: f64, hi: f64) -> Self {
        Self {
            window: VecDeque::with_capacity(max_points),
            max_points: max_points.max(3),
            horizon_s,
            fast: Ema::new(0.3),
            slow: Ema::new(0.05),
            pending: VecDeque::new(),
            acc: Accuracy::default(),
            lo,
            hi,
        }
    }

    fn score_due(&mut self, t: f64, actual: f64) {
        while let Some(p) = self.pending.front() {
            if p.due_s > t {
                break;
            }
            let p = self.pending.pop_front().unwrap();
            let n = self.acc.scored as f64;
            let em = (p.predicted - actual).abs();
            let en = (p.naive - actual).abs();
            self.acc.mae_model = (self.acc.mae_model * n + em) / (n + 1.0);
            self.acc.mae_naive = (self.acc.mae_naive * n + en) / (n + 1.0);
            self.acc.scored += 1;
        }
        // Bound memory if time jumps or samples stop.
        while self.pending.len() > 10_000 {
            self.pending.pop_front();
        }
    }

    /// Add an observation at time `t_s` (seconds, monotonic) and return a forecast
    /// once at least 3 points are available.
    pub fn observe(&mut self, t_s: f64, x: f64) -> Option<Forecast> {
        if !x.is_finite() || !t_s.is_finite() {
            return None;
        }
        if let Some(&(lt, _)) = self.window.back() {
            if t_s <= lt {
                return None; // non-monotonic time; ignore
            }
        }
        self.score_due(t_s, x);
        let ema_fast = self.fast.update(x);
        let ema_slow = self.slow.update(x);
        if self.window.len() == self.max_points {
            self.window.pop_front();
        }
        self.window.push_back((t_s, x));
        if self.window.len() < 3 {
            return None;
        }
        let slope = slope(&self.window)?;
        // Anchor the trend on the fast EMA to reduce noise.
        let predicted = (ema_fast + slope * self.horizon_s).clamp(self.lo, self.hi);
        self.pending.push_back(Pending {
            due_s: t_s + self.horizon_s,
            predicted,
            naive: x,
        });
        Some(Forecast {
            horizon_s: self.horizon_s,
            predicted,
            trend_per_min: slope * 60.0,
            ema_fast,
            ema_slow,
            window_points: self.window.len(),
            accuracy: self.acc,
        })
    }

    pub fn accuracy(&self) -> Accuracy {
        self.acc
    }
}

/// Least-squares slope (units per second).
fn slope(w: &VecDeque<(f64, f64)>) -> Option<f64> {
    let n = w.len() as f64;
    let t0 = w.front()?.0;
    let (mut st, mut sx, mut stt, mut stx) = (0.0, 0.0, 0.0, 0.0);
    for &(t, x) in w {
        let t = t - t0;
        st += t;
        sx += x;
        stt += t * t;
        stx += t * x;
    }
    let den = n * stt - st * st;
    if den.abs() < 1e-12 {
        return None;
    }
    Some((n * stx - st * sx) / den)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_trend_is_extrapolated() {
        let mut p = Predictor::new(30, 60.0, 0.0, 1.0);
        let mut f = None;
        for i in 0..30 {
            f = p.observe(i as f64, 0.2 + 0.001 * i as f64);
        }
        let f = f.unwrap();
        assert!((f.trend_per_min - 0.06).abs() < 1e-6, "{}", f.trend_per_min);
        assert!(f.predicted > 0.25 && f.predicted <= 0.32, "{}", f.predicted);
    }

    #[test]
    fn clamps() {
        let mut p = Predictor::new(10, 1000.0, 0.0, 1.0);
        let mut f = None;
        for i in 0..10 {
            f = p.observe(i as f64, 0.1 * i as f64);
        }
        assert_eq!(f.unwrap().predicted, 1.0);
    }

    #[test]
    fn beats_naive_on_ramp_and_scores() {
        let mut p = Predictor::new(20, 10.0, 0.0, 1.0);
        for i in 0..200 {
            p.observe(i as f64, 0.001 * i as f64);
        }
        let a = p.accuracy();
        assert!(a.scored > 150);
        assert!(a.relative_error().unwrap() < 0.5, "{a:?}");
    }

    #[test]
    fn rejects_bad_input() {
        let mut p = Predictor::new(10, 10.0, 0.0, 1.0);
        assert!(p.observe(0.0, f64::NAN).is_none());
        p.observe(5.0, 0.1);
        assert!(p.observe(4.0, 0.1).is_none());
    }

    proptest::proptest! {
        #[test]
        fn forecast_always_in_range(xs in proptest::collection::vec(-10.0f64..10.0, 1..100)) {
            let mut p = Predictor::new(16, 30.0, 0.0, 1.0);
            for (i, x) in xs.iter().enumerate() {
                if let Some(f) = p.observe(i as f64, *x) {
                    proptest::prop_assert!((0.0..=1.0).contains(&f.predicted));
                }
            }
        }
    }
}
