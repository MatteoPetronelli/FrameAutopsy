//! What the analysis thread does with each record: the window and trigger of every tracked game, its session summary,
//! the thread map and the CPU loads. The per-record methods never allocate.

use fa_capture::frames::Frame;
use fa_capture::record::{ColdRecord, HotRecord};
use fa_capture::threads::ThreadMap;
use fa_core::matrix::{GameId, Item, Matrix};
use fa_core::probe_plan::{eligible, CpuUsage};
use fa_core::series::{Block, Recorder};
use fa_core::summary::{Accumulator, Summary};
use fa_core::window::{
    closed_buffer, Closed, Event, FrameRec, Pool, ProbeSample, Snapshot, Spike, Tracker,
};

/// Games followed at once; further ones are ignored.
const MAX_GAMES: usize = 2;
const SUMMARY_MS: u64 = 10 * 60 * 1000;

/// In-game probes run only with the config opt-in, and never against a matrix game that forbids O4.
pub fn probes_allowed(opt_in: bool, matrix: &Matrix, games: &[GameId]) -> bool {
    opt_in && games.iter().all(|&g| matrix.enabled(g, Item::O4))
}

struct Game {
    pid: u32,
    name: String,
    tracker: Tracker,
    summary: Accumulator,
    series: Recorder,
    closed: Closed,
    session_ms: u64,
    period_ms: u64,
}

/// Frametimes ready for the worker, with the start of their session.
pub struct Series {
    pub session_ms: u64,
    pub block: Box<Block>,
}

#[derive(Debug, PartialEq)]
pub struct SessionSummary {
    pub game: String,
    pub session_ms: u64,
    pub ts_ms: u64,
    pub summary: Summary,
}

pub struct Analysis {
    hz: u64,
    games: Vec<Game>,
    pub pool: Pool,
    /// Blocks to store, drained by [`Self::take_series`]. Holds both blocks of every game: pushing never allocates.
    series: Vec<Series>,
    lost_ended: u64,
    pub threads: ThreadMap,
    usage: CpuUsage,
    /// Timestamp of the latest record, the analysis thread's notion of "now" in ticks.
    pub last_ts: u64,
}

impl Analysis {
    pub fn new(tick_hz: u64, now_ts: u64) -> Self {
        Self {
            hz: tick_hz,
            games: Vec::with_capacity(MAX_GAMES),
            pool: Pool::default(),
            series: Vec::with_capacity(2 * MAX_GAMES),
            lost_ended: 0,
            threads: ThreadMap::default(),
            usage: CpuUsage::new(now_ts),
            last_ts: now_ts,
        }
    }

    pub fn tracking(&self) -> bool {
        !self.games.is_empty()
    }

    /// Follows the running games `(pid, name)`. A game that stopped closes its incidents (collect them with
    /// [`Self::take_closed`] before calling this again) and yields its last summary.
    pub fn set_games(&mut self, running: &[(u32, String)], now_ms: u64) -> Vec<SessionSummary> {
        let mut out = Vec::new();
        for g in &mut self.games {
            if !running.iter().any(|(pid, _)| *pid == g.pid) {
                g.tracker.close_all(&mut g.closed);
                out.extend(summary(g, now_ms));
                self.series.extend(g.series.finish().map(|block| Series {
                    session_ms: g.session_ms,
                    block,
                }));
                self.lost_ended += std::mem::take(&mut g.series.lost);
            }
        }
        // A stopped game stays until its snapshots are taken.
        self.games
            .retain(|g| !g.closed.is_empty() || running.iter().any(|(pid, _)| *pid == g.pid));
        for (pid, name) in running {
            if self.games.len() < MAX_GAMES && !self.games.iter().any(|g| g.pid == *pid) {
                self.games.push(Game {
                    pid: *pid,
                    name: name.clone(),
                    tracker: Tracker::new(self.hz),
                    summary: Accumulator::new(self.hz),
                    series: Recorder::new(self.hz),
                    closed: closed_buffer(),
                    session_ms: now_ms,
                    period_ms: now_ms,
                });
            }
        }
        out
    }

    /// The summaries of the periods that lasted 10 minutes.
    pub fn due_summaries(&mut self, now_ms: u64) -> Vec<SessionSummary> {
        let mut out = Vec::new();
        for g in &mut self.games {
            if now_ms.saturating_sub(g.period_ms) >= SUMMARY_MS {
                out.extend(summary(g, now_ms));
                self.series.extend(g.series.rotate().map(|block| Series {
                    session_ms: g.session_ms,
                    block,
                }));
            }
        }
        out
    }

    pub fn hot(&mut self, record: &HotRecord) {
        let (ts, event) = match *record {
            HotRecord::CSwitch {
                ts, new_tid, cpu, ..
            } => {
                let is_game = self
                    .threads
                    .pid_of(new_tid)
                    .is_some_and(|p| self.games.iter().any(|g| g.pid == p));
                self.usage.switch(cpu, ts, new_tid, is_game);
                (ts, Event::Switch)
            }
            HotRecord::Dpc {
                ts,
                initial_time,
                routine,
                kind,
                ..
            } => (
                ts,
                Event::Dpc {
                    isr: kind == fa_capture::record::DpcKind::Isr,
                    ticks: ts.saturating_sub(initial_time),
                    routine,
                },
            ),
            HotRecord::DiskIo {
                ts, response, size, ..
            } => (
                ts,
                Event::Disk {
                    bytes: size,
                    response,
                },
            ),
            HotRecord::Present { ts, .. } | HotRecord::DxgPresent { ts, .. } => {
                self.last_ts = self.last_ts.max(ts);
                return;
            }
            HotRecord::FramesLost => return,
        };
        self.last_ts = self.last_ts.max(ts);
        for g in &mut self.games {
            g.tracker.event(ts, event);
        }
    }

    pub fn frame(&mut self, f: &Frame) {
        let Some(g) = self.games.iter_mut().find(|g| g.pid == f.pid) else {
            return;
        };
        g.summary.push(f.frametime);
        let rec = FrameRec {
            ts: f.ts,
            frametime: f.frametime,
        };
        if let Some(block) = g.series.push(rec) {
            self.series.push(Series {
                session_ms: g.session_ms,
                block,
            });
        }
        if g.tracker.frame(rec, &mut self.pool, &mut g.closed) == Some(Spike::New) {
            g.summary.stutters += 1;
        }
    }

    pub fn cold(&mut self, record: &ColdRecord) {
        self.threads.apply(record);
    }

    pub fn probe(&mut self, cpu: u16, khz: u32) {
        let s = ProbeSample {
            ts: self.last_ts,
            cpu,
            khz,
        };
        for g in &mut self.games {
            g.tracker.probe(s);
        }
    }

    /// The CPUs a probe may use, from the loads since the previous call. 0 without a game or without its threads.
    pub fn probe_mask(&mut self, cpus: &[(u32, u32)]) -> u64 {
        let loads = self.usage.take(self.last_ts);
        if self.games.is_empty() || self.threads.is_empty() {
            return 0;
        }
        eligible(cpus, &loads)
    }

    pub fn take_series(&mut self) -> impl Iterator<Item = Series> + '_ {
        self.series.drain(..)
    }

    /// Gives a stored block back to a game that has no spare one.
    pub fn recycle_block(&mut self, b: Box<Block>) {
        if let Some(g) = self.games.iter_mut().find(|g| g.series.needs_spare()) {
            g.series.recycle(b);
        }
    }

    /// Frames missing from the recorded frametimes since the start.
    pub fn lost_frames(&self) -> u64 {
        self.lost_ended + self.games.iter().map(|g| g.series.lost).sum::<u64>()
    }

    /// Hands every complete snapshot to `f` with the start of its session.
    pub fn take_closed(&mut self, mut f: impl FnMut(u64, Box<Snapshot>)) {
        for g in &mut self.games {
            g.tracker.close_before(self.last_ts, &mut g.closed);
            for s in g.closed.drain(..) {
                f(g.session_ms, s);
            }
        }
    }
}

fn summary(g: &mut Game, now_ms: u64) -> Option<SessionSummary> {
    g.period_ms = now_ms;
    g.summary.take().map(|summary| SessionSummary {
        game: g.name.clone(),
        session_ms: g.session_ms,
        ts_ms: now_ms,
        summary,
    })
}
