//! In-memory window, stutter trigger and snapshot assembly (lot 8). Everything is pre-sized at construction: pushing
//! records, triggering and copying a snapshot never allocate. All times are raw ticks of one timebase.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const PRE_S: u64 = 10;
pub const POST_S: u64 = 2;
pub const POOL_SLOTS: usize = 4;
/// Frames of the window: 10 s at 800 FPS.
const FRAMES: usize = 8192;
/// Frames of one snapshot: 12 s at 800 FPS; further frames are not copied.
const SNAP_FRAMES: usize = 9600;
/// Event buckets of 10 ms: 10.24 s.
const BUCKETS: usize = 1024;
const SNAP_BUCKETS: usize = 1300;
/// Probe samples: 12 s at 2 per second on 16 CPUs.
const PROBES: usize = 512;
/// Frames the rolling median can hold (1 s).
const MEDIAN: usize = 1024;
/// Fewer frames than this in the last second: no median, no trigger.
const MEDIAN_MIN: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRec {
    pub ts: u64,
    pub frametime: u64,
}

/// Kernel events of one 10 ms slice, aggregated. `index` is `ts / bucket width`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bucket {
    pub index: u64,
    pub cswitch: u32,
    pub dpc: u32,
    pub isr: u32,
    pub disk_ops: u32,
    pub disk_bytes: u64,
    pub disk_max_response: u64,
    pub dpc_ticks: u64,
    pub dpc_max_ticks: u64,
    /// Kernel address of the longest DPC or ISR of the slice.
    pub dpc_max_routine: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Switch,
    Dpc { isr: bool, ticks: u64, routine: u64 },
    Disk { bytes: u32, response: u64 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeSample {
    pub ts: u64,
    pub cpu: u16,
    pub khz: u32,
}

/// Fixed ring of the last `N` items, oldest overwritten.
pub struct Ring<T, const N: usize> {
    items: Box<[T]>,
    pushed: usize,
}

impl<T: Copy + Default, const N: usize> Default for Ring<T, N> {
    fn default() -> Self {
        Self {
            items: vec![T::default(); N].into_boxed_slice(),
            pushed: 0,
        }
    }
}

impl<T: Copy + Default, const N: usize> Ring<T, N> {
    pub fn push(&mut self, item: T) {
        self.items[self.pushed % N] = item;
        self.pushed = self.pushed.wrapping_add(1);
    }

    /// Oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        (self.pushed.saturating_sub(N)..self.pushed).map(|i| &self.items[i % N])
    }
}

struct Series {
    buckets: Box<[Bucket]>,
    width: u64,
}

impl Series {
    fn add(&mut self, ts: u64, e: Event) {
        let index = ts / self.width;
        let b = &mut self.buckets[index as usize % BUCKETS];
        if b.index > index {
            return; // older than the window
        }
        if b.index < index {
            *b = Bucket {
                index,
                ..Bucket::default()
            };
        }
        match e {
            Event::Switch => b.cswitch += 1,
            Event::Dpc {
                isr,
                ticks,
                routine,
            } => {
                if isr {
                    b.isr += 1;
                } else {
                    b.dpc += 1;
                }
                b.dpc_ticks += ticks;
                if ticks >= b.dpc_max_ticks {
                    b.dpc_max_ticks = ticks;
                    b.dpc_max_routine = routine;
                }
            }
            Event::Disk { bytes, response } => {
                b.disk_ops += 1;
                b.disk_bytes += u64::from(bytes);
                b.disk_max_response = b.disk_max_response.max(response);
            }
        }
    }

    /// Appends the non-empty buckets with `from <= index < to`, within the capacity of `out`.
    fn copy(&self, from: u64, to: u64, out: &mut Vec<Bucket>) {
        for index in from..to {
            let b = &self.buckets[index as usize % BUCKETS];
            if b.index == index && out.len() < out.capacity() {
                out.push(*b);
            }
        }
    }
}

/// Fires when a frametime exceeds 2 x the median of the last second AND that median + 4 ms.
pub struct Trigger {
    second: u64,
    margin: u64,
    recent: VecDeque<FrameRec>,
    sorted: Vec<u64>,
    last_spike: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spike {
    New,
    /// Less than 1 s after the previous spike: part of the same incident.
    Joined,
}

impl Trigger {
    pub fn new(tick_hz: u64) -> Self {
        Self {
            second: tick_hz,
            margin: tick_hz * 4 / 1000,
            recent: VecDeque::with_capacity(MEDIAN),
            sorted: Vec::with_capacity(MEDIAN),
            last_spike: None,
        }
    }

    fn forget_oldest(&mut self) {
        if let Some(old) = self.recent.pop_front() {
            if let Ok(i) = self.sorted.binary_search(&old.frametime) {
                self.sorted.remove(i);
            }
        }
    }

    pub fn push(&mut self, f: FrameRec) -> Option<Spike> {
        while self
            .recent
            .front()
            .is_some_and(|o| f.ts.saturating_sub(o.ts) > self.second)
        {
            self.forget_oldest();
        }
        let spike = (self.sorted.len() >= MEDIAN_MIN)
            .then(|| self.sorted[self.sorted.len() / 2])
            .filter(|&m| f.frametime > 2 * m && f.frametime > m + self.margin)
            .map(|_| {
                let joined = self
                    .last_spike
                    .is_some_and(|l| f.ts.saturating_sub(l) < self.second);
                self.last_spike = Some(f.ts);
                if joined {
                    Spike::Joined
                } else {
                    Spike::New
                }
            });
        if self.recent.len() == MEDIAN {
            self.forget_oldest();
        }
        self.recent.push_back(f);
        let i = self.sorted.partition_point(|&x| x < f.frametime);
        self.sorted.insert(i, f.frametime);
        spike
    }
}

#[derive(Debug, Default)]
pub struct Snapshot {
    pub trigger_ts: u64,
    /// Spikes coalesced into this incident.
    pub spikes: u32,
    pub frames: Vec<FrameRec>,
    pub buckets: Vec<Bucket>,
    pub probes: Vec<ProbeSample>,
}

/// Pre-allocated snapshot slots. An exhausted pool drops the incident and counts it: nothing is ever allocated.
pub struct Pool {
    // Boxed so that handing a slot around moves a pointer.
    #[allow(clippy::vec_box)]
    free: Vec<Box<Snapshot>>,
    pub dropped: u64,
}

impl Default for Pool {
    fn default() -> Self {
        let slot = || {
            Box::new(Snapshot {
                frames: Vec::with_capacity(SNAP_FRAMES),
                buckets: Vec::with_capacity(SNAP_BUCKETS),
                probes: Vec::with_capacity(PROBES),
                ..Snapshot::default()
            })
        };
        Self {
            free: (0..POOL_SLOTS).map(|_| slot()).collect(),
            dropped: 0,
        }
    }
}

impl Pool {
    pub fn recycle(&mut self, mut s: Box<Snapshot>) {
        s.frames.clear();
        s.buckets.clear();
        s.probes.clear();
        if self.free.len() < POOL_SLOTS {
            self.free.push(s);
        }
    }
}

/// Closed snapshots, ready for the worker. Size it with [`closed_buffer`] so that pushing never allocates.
#[allow(clippy::vec_box)]
pub type Closed = Vec<Box<Snapshot>>;

pub fn closed_buffer() -> Closed {
    Vec::with_capacity(POOL_SLOTS)
}

/// The window of one tracked game and its open incidents.
pub struct Tracker {
    hz: u64,
    frames: Ring<FrameRec, FRAMES>,
    series: Series,
    probes: Ring<ProbeSample, PROBES>,
    trigger: Trigger,
    open: Closed,
}

impl Tracker {
    pub fn new(tick_hz: u64) -> Self {
        Self {
            hz: tick_hz,
            frames: Ring::default(),
            series: Series {
                buckets: vec![Bucket::default(); BUCKETS].into_boxed_slice(),
                width: (tick_hz / 100).max(1),
            },
            probes: Ring::default(),
            trigger: Trigger::new(tick_hz),
            open: closed_buffer(),
        }
    }

    pub fn event(&mut self, ts: u64, e: Event) {
        self.series.add(ts, e);
    }

    pub fn probe(&mut self, s: ProbeSample) {
        self.probes.push(s);
    }

    /// Adds a frame. Returns the spike it made, if any; snapshots that are now complete go to `closed`.
    pub fn frame(&mut self, f: FrameRec, pool: &mut Pool, closed: &mut Closed) -> Option<Spike> {
        self.close_before(f.ts, closed);
        self.frames.push(f);
        let spike = self.trigger.push(f)?;
        match spike {
            Spike::Joined => {
                if let Some(s) = self.open.last_mut() {
                    s.spikes += 1;
                }
            }
            Spike::New => match pool.free.pop() {
                Some(mut s) => {
                    s.trigger_ts = f.ts;
                    s.spikes = 1;
                    let from = f.ts.saturating_sub(PRE_S * self.hz);
                    let room = s.frames.capacity();
                    s.frames.extend(
                        self.frames
                            .iter()
                            .filter(|x| x.ts >= from)
                            .take(room)
                            .copied(),
                    );
                    let w = self.series.width;
                    self.series.copy(from / w, f.ts / w, &mut s.buckets);
                    self.open.push(s);
                }
                None => pool.dropped += 1,
            },
        }
        Some(spike)
    }

    /// Closes the incidents whose 2 s after the trigger are over at `now`.
    pub fn close_before(&mut self, now: u64, closed: &mut Closed) {
        let post = POST_S * self.hz;
        while self.open.first().is_some_and(|s| now > s.trigger_ts + post) {
            let s = self.open.remove(0);
            closed.push(self.finish(s));
        }
    }

    /// Closes everything now (the game stopped).
    pub fn close_all(&mut self, closed: &mut Closed) {
        while !self.open.is_empty() {
            let s = self.open.remove(0);
            closed.push(self.finish(s));
        }
    }

    /// Appends what happened after the trigger (still in the window: it spans 10 s) to the slot.
    fn finish(&self, mut s: Box<Snapshot>) -> Box<Snapshot> {
        let (t, end) = (s.trigger_ts, s.trigger_ts + POST_S * self.hz);
        let room = s.frames.capacity() - s.frames.len();
        s.frames.extend(
            self.frames
                .iter()
                .filter(|x| x.ts > t && x.ts <= end)
                .take(room)
                .copied(),
        );
        let w = self.series.width;
        self.series.copy(t / w, end / w + 1, &mut s.buckets);
        let from = t.saturating_sub(PRE_S * self.hz);
        let room = s.probes.capacity();
        s.probes.extend(
            self.probes
                .iter()
                .filter(|p| p.ts >= from && p.ts <= end)
                .take(room)
                .copied(),
        );
        s
    }
}
