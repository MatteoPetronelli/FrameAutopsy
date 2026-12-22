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
            // Per CPU: first and last sample, and the last one's duration. Its rest falls after the span, so it
            // is left out of the duty cycle (counting it would overstate a handful of samples by 1/n).
            let mut seen = [(0u64, 0u64, 0u64, 0u64); MAX_CPUS];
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
                        let e = &mut seen[cpu];
                        if e.3 == 0 {
                            e.0 = now;
                        }
                        (e.1, e.2, e.3) = (now, ticks, e.3 + 1);
                        let _ = tx.try_send((cpu as u16, khz));
                    }
                }
                if since.elapsed() >= REPORT {
                    let duty = (0..MAX_CPUS)
                        .filter(|&c| seen[c].3 >= 2)
                        .map(|c| {
                            let (first, last, last_ticks, _) = seen[c];
                            (spent[c] - last_ticks) as f64 * 100.0 / (last - first) as f64
                        })
                        .fold(0.0, f64::max);
                    if total > 0 {
                        log.lock().unwrap().line(&format!(
                            "probe duty: {total} samples, worst CPU {duty:.5} % of its sampling time (cap 0.01 %)"
                        ));
                    }
                    (spent, seen, total, since) =
                        ([0; MAX_CPUS], [(0, 0, 0, 0); MAX_CPUS], 0, Instant::now());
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
