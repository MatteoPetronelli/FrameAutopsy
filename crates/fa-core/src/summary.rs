//! Session summary over one period: a fixed histogram of frametimes (0.1 ms bins up to 500 ms), so adding a frame
//! never allocates. Percentiles are accurate to one bin.

use serde::{Deserialize, Serialize};

const BINS: usize = 5000;
const BINS_PER_MS: u64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub frames: u64,
    pub avg_fps: f64,
    /// FPS of the mean frametime of the worst 1 % of the frames (rounded up to a whole frame).
    pub low1_fps: f64,
    /// Same for the worst 0.1 %.
    pub low01_fps: f64,
    pub p99_ms: f64,
    pub stutters: u32,
}

pub struct Accumulator {
    hz: u64,
    hist: Box<[u32]>,
    frames: u64,
    ticks: u64,
    /// Frames past the last bin keep their exact total.
    over: u64,
    over_ticks: u64,
    pub stutters: u32,
}

impl Accumulator {
    pub fn new(tick_hz: u64) -> Self {
        Self {
            hz: tick_hz,
            hist: vec![0; BINS].into_boxed_slice(),
            frames: 0,
            ticks: 0,
            over: 0,
            over_ticks: 0,
            stutters: 0,
        }
    }

    pub fn push(&mut self, frametime: u64) {
        self.frames += 1;
        self.ticks += frametime;
        let bin = (u128::from(frametime) * u128::from(1000 * BINS_PER_MS) / u128::from(self.hz))
            .try_into()
            .unwrap_or(usize::MAX);
        match self.hist.get_mut::<usize>(bin) {
            Some(n) => *n += 1,
            None => {
                self.over += 1;
                self.over_ticks += frametime;
            }
        }
    }

    /// Mean frametime in ms of the `count` slowest frames.
    fn worst_mean_ms(&self, count: u64) -> f64 {
        let mut left = count;
        let mut sum = 0.0;
        if self.over > 0 {
            let take = self.over.min(left);
            sum +=
                take as f64 * (self.over_ticks as f64 / self.over as f64 * 1000.0 / self.hz as f64);
            left -= take;
        }
        for (i, &n) in self.hist.iter().enumerate().rev() {
            if left == 0 {
                break;
            }
            let take = u64::from(n).min(left);
            sum += take as f64 * (i as f64 + 0.5) / BINS_PER_MS as f64;
            left -= take;
        }
        sum / count as f64
    }

    /// Upper edge of the bin holding the 99th percentile.
    fn p99_ms(&self) -> f64 {
        let rank = (self.frames * 99).div_ceil(100);
        let mut seen = 0;
        for (i, &n) in self.hist.iter().enumerate() {
            seen += u64::from(n);
            if seen >= rank {
                return (i + 1) as f64 / BINS_PER_MS as f64;
            }
        }
        self.over_ticks as f64 / self.over.max(1) as f64 * 1000.0 / self.hz as f64
    }

    /// The summary of the period, then starts a new one. `None` without frames.
    pub fn take(&mut self) -> Option<Summary> {
        let out = (self.frames > 0 && self.ticks > 0).then(|| Summary {
            frames: self.frames,
            avg_fps: self.frames as f64 * self.hz as f64 / self.ticks as f64,
            low1_fps: 1000.0 / self.worst_mean_ms(self.frames.div_ceil(100)),
            low01_fps: 1000.0 / self.worst_mean_ms(self.frames.div_ceil(1000)),
            p99_ms: self.p99_ms(),
            stutters: self.stutters,
        });
        self.hist.fill(0);
        (
            self.frames,
            self.ticks,
            self.over,
            self.over_ticks,
            self.stutters,
        ) = (0, 0, 0, 0, 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_frametimes_give_known_values() {
        // 1 tick = 1 us. 60 000 frames: 59 340 at 10 ms, 600 at 20 ms, 60 at 100 ms.
        let mut a = Accumulator::new(1_000_000);
        for (n, ft) in [(59_340, 10_000), (600, 20_000), (60, 100_000)] {
            for _ in 0..n {
                a.push(ft);
            }
        }
        a.stutters = 3;
        let s = a.take().unwrap();
        assert_eq!((s.frames, s.stutters), (60_000, 3));
        let total_s = 59_340.0 * 0.01 + 600.0 * 0.02 + 60.0 * 0.1;
        assert!((s.avg_fps - 60_000.0 / total_s).abs() < 1e-9);
        // Worst 600 frames: 60 at 100 ms and 540 at 20 ms, mean 28 ms. Worst 60: all at 100 ms.
        assert!((s.low1_fps - 1000.0 / 28.0).abs() < 0.2, "{}", s.low1_fps);
        assert!((s.low01_fps - 10.0).abs() < 0.1, "{}", s.low01_fps);
        // Rank 59 400 falls in the 20 ms frames.
        assert!((s.p99_ms - 20.1).abs() < 1e-9, "{}", s.p99_ms);
        assert_eq!(a.take(), None, "reset");
    }

    #[test]
    fn frames_past_the_histogram_keep_their_duration() {
        let mut a = Accumulator::new(1_000_000);
        a.push(2_000_000);
        let s = a.take().unwrap();
        assert_eq!((s.low1_fps, s.p99_ms), (0.5, 2000.0));
    }
}
