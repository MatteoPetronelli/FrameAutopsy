//! Own-overhead averages for the status block (design D-9): CPU as 1/1000 of one logical CPU averaged over the last 30
//! minutes (or since start while younger), current and peak private memory. One sample per second.

/// Seconds in the averaging window.
pub const WINDOW_S: usize = 1800;

pub struct Overhead {
    per_second_us: Vec<u32>,
    head: usize,
    len: usize,
    last_cpu_100ns: Option<u64>,
    private_kib: u64,
    peak_kib: u64,
}

impl Default for Overhead {
    fn default() -> Self {
        Self {
            per_second_us: vec![0; WINDOW_S],
            head: 0,
            len: 0,
            last_cpu_100ns: None,
            private_kib: 0,
            peak_kib: 0,
        }
    }
}

impl Overhead {
    /// Feed the cumulative CPU time (100 ns units) and the private bytes, once per second.
    pub fn sample(&mut self, cpu_100ns: u64, private_bytes: u64) {
        if let Some(prev) = self.last_cpu_100ns {
            let us = (cpu_100ns.saturating_sub(prev) / 10).min(u64::from(u32::MAX)) as u32;
            self.per_second_us[self.head] = us;
            self.head = (self.head + 1) % WINDOW_S;
            self.len = (self.len + 1).min(WINDOW_S);
        }
        self.last_cpu_100ns = Some(cpu_100ns);
        self.private_kib = private_bytes / 1024;
        self.peak_kib = self.peak_kib.max(self.private_kib);
    }

    /// 1/1000 of one logical CPU: 10 means 1 %.
    pub fn cpu_permille(&self) -> u64 {
        if self.len == 0 {
            return 0;
        }
        let sum: u64 = self.per_second_us.iter().map(|&v| u64::from(v)).sum();
        sum / (self.len as u64 * 1000)
    }

    pub fn private_kib(&self) -> u64 {
        self.private_kib
    }

    pub fn peak_kib(&self) -> u64 {
        self.peak_kib
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_average_follows_the_window_and_the_peak_stays() {
        let mut o = Overhead::default();
        assert_eq!(o.cpu_permille(), 0);
        // 5 ms of CPU per second = 0.5 % = 5 permille, for 100 s
        for s in 0..=100u64 {
            o.sample(s * 50_000, (10 + s) * 1024 * 1024);
        }
        assert_eq!(o.cpu_permille(), 5);
        assert_eq!(o.private_kib(), 110 * 1024);
        // a full window of 20 ms/s (2 %) pushes the old 0.5 % out
        let base = 100 * 50_000;
        for s in 1..=WINDOW_S as u64 {
            o.sample(base + s * 200_000, 20 * 1024 * 1024);
        }
        assert_eq!(o.cpu_permille(), 20);
        assert_eq!(o.peak_kib(), 110 * 1024);
        assert_eq!(o.private_kib(), 20 * 1024);
    }
}
