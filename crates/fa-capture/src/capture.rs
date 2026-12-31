//! The consumer-side pipeline: decode one event, push the record, count what happened. Allocation-free.
//!
//! ETW delivers events in packets of up to one second, larger than a ring. A full ring therefore makes the callback wait
//! for the analysis thread while ETW keeps the following events in its own buffers. The wait is bounded, and it blocks
//! only our own ETW consumer thread.

use crate::decode::{decode, Decoded};
use crate::record::{ColdRecord, HotRecord};
use crate::view::EventView;
use fa_sync::spsc::Producer;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest wait on a full ring before a record is dropped (calibrate). ETW holds up to 32 MiB of events meanwhile.
pub const MAX_WAIT: Duration = Duration::from_millis(500);

/// Events between two readings of the CPU time of the thread.
const CPU_EVERY: u64 = 1 << 14;

/// A snapshot of the counters. Shown by `fa capture`; a rising `*_dropped` means the consumer is too slow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub events: u64,
    pub hot: u64,
    pub cold: u64,
    pub ignored: u64,
    pub unknown_version: u64,
    pub malformed: u64,
    /// Kernel activity records dropped (context switches, DPC, ISR, disk).
    pub hot_dropped: u64,
    pub cold_dropped: u64,
    /// Present events dropped: each one could have made a false long frame.
    pub frames_dropped: u64,
    /// Notices of a loss inside ETW: each one breaks the frame chains.
    pub loss_notices: u64,
    /// Longest wait on a full ring: how late the analysis thread was.
    pub longest_wait_us: u64,
    /// CPU time of the ETW thread so far, 100 ns units: its own work, decoding and pushing.
    pub cpu_100ns: u64,
}

/// The live counters, readable from any thread while the callback updates them.
#[derive(Debug, Default)]
pub struct SharedStats {
    events: AtomicU64,
    hot: AtomicU64,
    cold: AtomicU64,
    ignored: AtomicU64,
    unknown_version: AtomicU64,
    malformed: AtomicU64,
    hot_dropped: AtomicU64,
    cold_dropped: AtomicU64,
    frames_dropped: AtomicU64,
    loss_notices: AtomicU64,
    longest_wait_us: AtomicU64,
    cpu_100ns: AtomicU64,
    stopping: AtomicBool,
}

/// One writer (the callback thread), so a plain load and store is enough: no locked instruction on the hot path.
fn bump(c: &AtomicU64) {
    c.store(c.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
}

impl SharedStats {
    /// Call before closing the ETW session: closing waits for the callback, which must not wait for a ring nobody drains.
    pub fn stop_waiting(&self) {
        self.stopping.store(true, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Stats {
        let g = |c: &AtomicU64| c.load(Ordering::Relaxed);
        Stats {
            events: g(&self.events),
            hot: g(&self.hot),
            cold: g(&self.cold),
            ignored: g(&self.ignored),
            unknown_version: g(&self.unknown_version),
            malformed: g(&self.malformed),
            hot_dropped: g(&self.hot_dropped),
            cold_dropped: g(&self.cold_dropped),
            frames_dropped: g(&self.frames_dropped),
            loss_notices: g(&self.loss_notices),
            longest_wait_us: g(&self.longest_wait_us),
            cpu_100ns: g(&self.cpu_100ns),
        }
    }
}

/// One ring end that waits when the ring is full.
struct Pipe<T: Copy + Send> {
    ring: Producer<T>,
    /// The last wait was in vain: drop at once until a push succeeds, so a dead consumer costs one wait in all.
    gave_up: bool,
}

impl<T: Copy + Send> Pipe<T> {
    /// `false` when the record is dropped.
    fn push(&mut self, value: T, s: &SharedStats) -> bool {
        if self.ring.push(value).is_ok() {
            self.gave_up = false;
            return true;
        }
        if self.gave_up {
            return false;
        }
        let start = Instant::now();
        let mut sent = false;
        while !sent && !s.stopping.load(Ordering::Relaxed) {
            if start.elapsed() >= MAX_WAIT {
                self.gave_up = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
            sent = self.ring.push(value).is_ok();
        }
        let us = start.elapsed().as_micros() as u64;
        if us > s.longest_wait_us.load(Ordering::Relaxed) {
            s.longest_wait_us.store(us, Ordering::Relaxed);
        }
        sent
    }
}

pub struct Capture {
    hot: Pipe<HotRecord>,
    cold: Pipe<ColdRecord>,
    /// A present event was dropped, here or inside ETW, and its marker is not in the ring yet.
    frames_lost: bool,
    stats: Arc<SharedStats>,
}

impl Capture {
    pub fn new(hot: Producer<HotRecord>, cold: Producer<ColdRecord>) -> Self {
        Self {
            hot: Pipe {
                ring: hot,
                gave_up: false,
            },
            cold: Pipe {
                ring: cold,
                gave_up: false,
            },
            frames_lost: false,
            stats: Arc::new(SharedStats::default()),
        }
    }

    /// Called for every event, from the ETW callback.
    pub fn on_event(&mut self, view: &EventView<'_>) {
        let s = &*self.stats;
        bump(&s.events);
        if s.events.load(Ordering::Relaxed).is_multiple_of(CPU_EVERY) {
            if let Ok(t) = fa_win::selfstat::own_thread_cpu() {
                s.cpu_100ns.store(t, Ordering::Relaxed);
            }
        }
        match decode(view) {
            // The marker goes in front of the next record.
            Decoded::Hot(HotRecord::FramesLost) => {
                bump(&s.hot);
                bump(&s.loss_notices);
                self.frames_lost = true;
            }
            Decoded::Hot(r) => {
                bump(&s.hot);
                // The marker goes first, or not at all with what follows: a frame must never overtake it.
                if self.frames_lost && self.hot.push(HotRecord::FramesLost, s) {
                    self.frames_lost = false;
                }
                if self.frames_lost || !self.hot.push(r, s) {
                    if matches!(r, HotRecord::Present { .. } | HotRecord::DxgPresent { .. }) {
                        bump(&s.frames_dropped);
                        self.frames_lost = true;
                    } else {
                        bump(&s.hot_dropped);
                    }
                }
            }
            Decoded::Cold(r) => {
                bump(&s.cold);
                if !self.cold.push(r, s) {
                    bump(&s.cold_dropped);
                }
            }
            Decoded::Ignored => bump(&s.ignored),
            Decoded::UnknownVersion => bump(&s.unknown_version),
            Decoded::Malformed => bump(&s.malformed),
        }
    }

    /// A handle on the live counters, to read them while the capture runs.
    pub fn shared_stats(&self) -> Arc<SharedStats> {
        Arc::clone(&self.stats)
    }

    pub fn stats(&self) -> Stats {
        self.stats.snapshot()
    }
}
