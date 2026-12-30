use std::collections::VecDeque;

pub const SECONDS: usize = 60;

#[derive(Default)]
pub struct History {
    values: VecDeque<f64>,
    pub bounds: Option<(u64, u64)>,
}

impl History {
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn push(&mut self, value: f64) {
        if self.values.len() == SECONDS {
            self.values.pop_front();
        }
        self.values.push_back(value);
    }

    // A missed second is a gap, not a zero. Never iterate over a long pause.
    pub fn record(&mut self, steps: usize, value: Option<f64>) {
        if steps >= SECONDS {
            self.values.clear();
        } else if steps == 0 {
            self.values.pop_back();
        } else if !self.values.is_empty() {
            for _ in 1..steps {
                self.push(f64::NAN);
            }
        }
        if value.is_some() || !self.values.is_empty() {
            self.push(value.unwrap_or(f64::NAN));
        }
    }

    pub fn dot_columns(&self, width: usize) -> impl Iterator<Item = f64> + '_ {
        let first_sample = SECONDS - self.values.len();
        (0..width).map(move |column| {
            let start = column * SECONDS / width;
            let end = ((column + 1) * SECONDS / width).max(start + 1);
            // Keep the time scale fixed and preserve peaks when downsampling.
            let local = start.saturating_sub(first_sample)..end.saturating_sub(first_sample);
            self.values.range(local).copied().fold(0.0, f64::max)
        })
    }

    pub fn sparkline(&self, width: usize) -> String {
        const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        if self.values.is_empty() {
            return String::new();
        }
        let max = self.values.iter().copied().fold(1.0, f64::max);
        let first_sample = SECONDS - self.values.len();
        let bars = width.min(SECONDS);
        (0..bars)
            .map(|bar| {
                // Use the same fixed window as the dot charts. Unsampled
                // seconds leave a gap and never lower a bin's average.
                let start = (bar * SECONDS / bars).saturating_sub(first_sample);
                let end = ((bar + 1) * SECONDS / bars).saturating_sub(first_sample);
                let mut count = 0;
                let mut sum = 0.;
                for &value in self.values.range(start..end).filter(|v| v.is_finite()) {
                    count += 1;
                    sum += value;
                }
                if count == 0 {
                    return ' ';
                }
                let average = sum / count as f64;
                let level = (average / max * LEVELS.len() as f64) as usize;
                LEVELS[level.min(LEVELS.len() - 1)]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{History, SECONDS};

    #[test]
    fn sparkline_right_aligns_filled_bars_during_startup() {
        let mut history = History::default();
        assert!(history.sparkline(3).is_empty());

        for value in [0.0, 0.33, 0.66, 1.0, 0.0] {
            history.push(value);
        }
        assert_eq!(
            history.sparkline(SECONDS),
            format!("{}▁▃▆█▁", " ".repeat(SECONDS - 5))
        );
        assert!(history.sparkline(0).is_empty());
    }

    #[test]
    fn sparkline_averages_bins_at_small_widths() {
        let mut history = History::default();
        history.push(0.5);
        assert_eq!(history.sparkline(2), " ▅");

        for value in [0.0, 1.0, 1.0] {
            history.push(value);
        }
        assert_eq!(history.sparkline(30), format!("{}▃█", " ".repeat(28)));
    }

    #[test]
    fn sparkline_advances_one_second_when_the_history_is_full() {
        let mut history = History::default();
        history.push(4.0);
        history.push(0.5);
        for _ in 2..SECONDS {
            history.push(0.0);
        }
        assert!(history.sparkline(SECONDS).starts_with("█▂"));

        history.push(1.0);
        let trend = history.sparkline(SECONDS);
        assert_eq!(trend.chars().count(), SECONDS);
        assert!(trend.starts_with("▅▁"));
        assert!(trend.ends_with('█'));
    }
}

// One numeric pair per sample. NaN denotes an unavailable value, never a measured zero.
#[derive(Default)]
pub struct Trace {
    points: VecDeque<(std::time::Instant, f64, f64)>,
    streak: u8,
}
pub const MEMORY_COLOR: ratatui::style::Color = ratatui::style::Color::Rgb(182, 153, 226);
#[derive(Default)]
pub struct Plots {
    pub cpu: History,
    pub memory: History,
}

impl Trace {
    pub fn record(
        &mut self,
        at: std::time::Instant,
        cpu: Option<f64>,
        mem: Option<u64>,
        cores: usize,
    ) -> bool {
        let adjacent = self
            .points
            .back()
            .is_some_and(|p| at.duration_since(p.0).as_millis() < 1500);
        if !adjacent || cpu.is_none_or(|v| v * (cores as f64) < 90.) {
            self.streak = 0;
        }
        if cpu.is_some_and(|v| v * cores as f64 >= 90.) {
            self.streak = self.streak.saturating_add(1);
        }
        while self.points.len() >= SECONDS
            || self
                .points
                .front()
                .is_some_and(|p| at.duration_since(p.0).as_secs() >= SECONDS as u64)
        {
            self.points.pop_front();
        }
        self.points.push_back((
            at,
            cpu.unwrap_or(f64::NAN),
            mem.map_or(f64::NAN, |m| m as f64),
        ));
        self.streak >= 3
    }

    pub fn plots(&self) -> Plots {
        let mut out = Plots::default();
        let Some(&(end, _, _)) = self.points.back() else {
            return out;
        };
        let (mut lo, mut hi) = (f64::INFINITY, 0f64);
        for &(_, _, m) in &self.points {
            lo = lo.min(m);
            hi = hi.max(m);
        }
        if lo.is_finite() {
            let span = (hi - lo).max(16. * 1048576.).max(hi * 0.05);
            lo = ((hi + lo - span) / 2. - span * 0.06).max(0.);
            hi = lo + span * 1.12;
            out.memory.bounds = Some((lo as u64, hi as u64));
        }
        // Assign wall-clock slots relative to the latest point. A quick
        // pause/resume may put two samples in one slot. The latest wins.
        let start = self.points.front().unwrap().0;
        let age = |at| (end.duration_since(at).as_secs_f64().round() as usize).min(SECONDS - 1);
        let oldest = age(start);
        out.cpu.values.resize(oldest + 1, f64::NAN);
        out.memory.values.resize(oldest + 1, f64::NAN);
        for &(at, c, m) in &self.points {
            let index = oldest - age(at);
            out.cpu.values[index] = c;
            out.memory.values[index] = (m - lo) * 100. / (hi - lo);
        }
        out
    }
}
impl History {
    pub fn compact(&self, width: usize) -> String {
        let levels = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        let first = SECONDS - self.len();
        (0..width)
            .map(|i| {
                let a = (i * SECONDS / width).saturating_sub(first);
                let b = ((i + 1) * SECONDS / width).saturating_sub(first);
                let v = self.values.range(a..b).copied().fold(f64::NAN, f64::max);
                if v.is_nan() {
                    ' '
                } else {
                    levels[((v / 100. * 8.) as usize).min(7)]
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn hot_requires_three_consecutive_valid_samples() {
        for cores in [8, 10, 16] {
            let mut t = Trace::default();
            let base = Instant::now();
            let mut tick = |s, load: Option<f64>| {
                t.record(
                    base + Duration::from_secs(s),
                    load.map(|v| v / cores as f64),
                    None,
                    cores,
                )
            };
            assert!(!tick(0, None));
            assert!(!tick(1, Some(90.)));
            assert!(!tick(2, Some(200.)));
            assert!(tick(3, Some(90.)));
            assert!(!tick(4, Some(89.9)));
            assert!(!tick(5, Some(99.)));
            assert!(!tick(6, Some(99.)));
            assert!(!tick(8, Some(99.)));
            assert!(!tick(9, None));
        }
    }
    #[test]
    fn gaps_do_not_join_stale_samples_or_shift_neighbors() {
        let mut h = History::default();
        h.record(1, Some(1.));
        h.record(3, Some(1.));
        assert!(h.sparkline(60).ends_with("█  █"));
        assert!(h.sparkline(30).ends_with("██"));
        h.record(60, None);
        assert_eq!(h.len(), 0);
        let start = Instant::now();
        let mut trace = Trace::default();
        for ms in [0, 1000, 1050] {
            trace.record(start + Duration::from_millis(ms), Some(ms as f64), None, 8);
        }
        let plot = trace.plots();
        assert_eq!(plot.cpu.len(), 2);
        assert_eq!(plot.cpu.values[1], 1050.);
    }

    #[test]
    fn trace_handles_gaps_and_expires_old_values() {
        let mut t = Trace::default();
        let start = Instant::now();
        for second in 0..=60 {
            t.record(
                start + Duration::from_secs(second),
                Some(second as f64),
                Some(1 << 30),
                8,
            );
        }
        let p = t.plots();
        assert_eq!(p.cpu.len(), 60);
        assert_eq!(p.cpu.values[0], 1.);
        let (lo, hi) = p.memory.bounds.unwrap();
        assert!(lo < 1 << 30 && hi > 1 << 30 && hi - lo >= 16 << 20);
        t.record(start + Duration::from_secs(63), None, None, 8);
        assert!(
            t.plots()
                .cpu
                .values
                .iter()
                .rev()
                .take(3)
                .all(|x| x.is_nan())
        );
        t.record(start + Duration::from_secs(130), None, None, 8);
        assert_eq!(t.plots().cpu.len(), 1);
        assert!(t.plots().memory.bounds.is_none());
    }
}
