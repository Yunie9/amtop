use std::collections::VecDeque;

pub const SECONDS: usize = 60;

#[derive(Default)]
pub struct History(VecDeque<f64>);

impl History {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn push(&mut self, value: f64) {
        if self.0.len() == SECONDS {
            self.0.pop_front();
        }
        self.0.push_back(value);
    }

    pub fn dot_columns(&self, width: usize) -> impl Iterator<Item = f64> + '_ {
        let first_sample = SECONDS - self.0.len();
        (0..width).map(move |column| {
            let start = column * SECONDS / width;
            let end = ((column + 1) * SECONDS / width).max(start + 1);
            // Keep the time scale fixed and preserve peaks when downsampling.
            let local = start.saturating_sub(first_sample)..end.saturating_sub(first_sample);
            self.0.range(local).copied().fold(0.0, f64::max)
        })
    }

    pub fn sparkline(&self, width: usize) -> String {
        const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        if self.0.is_empty() {
            return String::new();
        }
        let max = self.0.iter().copied().fold(1.0, f64::max);
        let first_sample = SECONDS - self.0.len();
        let bars = width.min(SECONDS);
        (0..bars)
            .map(|bar| {
                // Use the same fixed window as the dot charts. Unsampled
                // seconds leave a gap and never lower a bin's average.
                let start = (bar * SECONDS / bars).saturating_sub(first_sample);
                let end = ((bar + 1) * SECONDS / bars).saturating_sub(first_sample);
                if start == end {
                    return ' ';
                }
                let average = self.0.range(start..end).sum::<f64>() / (end - start) as f64;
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
