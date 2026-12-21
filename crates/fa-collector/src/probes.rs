//! The in-game probe thread: one frequency sample at a time on an eligible CPU, duty capped per CPU.

use crate::log::Log;
use fa_core::probe_plan::{Duty, MAX_CPUS};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_millis(50);
const REPORT: Duration = Duration::from_secs(60);

pub struct Probes {
    /// Eligible CPUs, published by the analysis thread; 0 stops the sampling.
    pub mask: Arc<AtomicU64>,
    /// `(cpu, kHz)`.
    pub samples: Receiver<(u16, u32)>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Probes {
    pub fn start(log: Arc<Mutex<Log>>) -> Self {
        let mask = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, samples) = sync_channel(64);
        let (m, s) = (Arc::clone(&mask), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            let tsc_hz = fa_win::clock::Clock::new().hz();
            let epoch = Instant::now();
            let ns = |d: Duration| d.as_nanos() as u64;
            let mut duty = Duty::new(1_000_000_000);
            let mut spent = [0u64; MAX_CPUS];
            let (mut total, mut next, mut since) = (0u64, 0usize, epoch);
            // Span of the sampling, so that idle time does not dilute the reported duty cycle.
            let (mut first, mut last) = (None, 0u64);
            while !s.load(Ordering::Relaxed) {
                std::thread::sleep(PAUSE);
                let mask = m.load(Ordering::Relaxed);
                let now = ns(epoch.elapsed());
                let ready = (0..MAX_CPUS)
                    .map(|i| (next + i) % MAX_CPUS)
                    .find(|&c| mask >> c & 1 == 1 && duty.ready(c, now));
                if let Some(cpu) = ready {
                    next = cpu + 1;
                    let start = Instant::now();
                    if let Ok(khz) = fa_probe::freq::sample_once(cpu as u32, tsc_hz) {
                        let ticks = ns(start.elapsed());
                        duty.ran(cpu, now, ticks);
                        spent[cpu] += ticks;
                        total += 1;
                        first.get_or_insert(now);
                        last = now;
                        let _ = tx.try_send((cpu as u16, khz));
                    }
                }
                if since.elapsed() >= REPORT {
                    if let Some(first) = first.take() {
                        let span = (last - first).max(1_000_000_000);
                        let worst = spent.iter().max().copied().unwrap_or(0);
                        log.lock().unwrap().line(&format!(
                            "probe duty: {total} samples over {:.1} s, worst CPU {:.5} % of that time (cap 0.01 %)",
                            span as f64 / 1e9,
                            worst as f64 * 100.0 / span as f64
                        ));
                    }
                    (spent, total, since) = ([0; MAX_CPUS], 0, Instant::now());
                }
            }
        });
        Self {
            mask,
            samples,
            stop,
            thread,
        }
    }

    pub fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
    }
}
