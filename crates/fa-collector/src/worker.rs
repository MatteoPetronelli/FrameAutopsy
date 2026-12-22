//! The storage worker: encodes and stores incidents and summaries, applies retention, returns the snapshot slots.

use crate::analysis::{Series, SessionSummary};
use crate::log::Log;
use fa_core::series::Block;
use fa_core::window::{Snapshot, POOL_SLOTS};
use fa_storage::{encode, encode_block, Context, Retention, Store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const RETAIN_EVERY: Duration = Duration::from_secs(3600);

pub enum Job {
    Incident {
        session_ms: u64,
        ts_ms: u64,
        tick_hz: u64,
        snapshot: Box<Snapshot>,
        processes: Vec<(u32, String)>,
    },
    Summary(SessionSummary),
    Series {
        series: Series,
        ts_ms: u64,
        tick_hz: u64,
    },
}

#[derive(Default)]
pub struct Stored {
    pub incidents: AtomicU64,
    pub failed: AtomicU64,
}

pub struct Worker {
    pub jobs: SyncSender<Job>,
    /// Snapshot slots coming back to the pool.
    pub slots: Receiver<Box<Snapshot>>,
    /// Frametime blocks coming back to the recorders.
    pub blocks: Receiver<Box<Block>>,
    pub stored: Arc<Stored>,
    thread: JoinHandle<()>,
}

impl Worker {
    pub fn start(path: PathBuf, retention: Retention, log: Arc<Mutex<Log>>) -> Self {
        // Room for every slot plus the summaries and blocks: the analysis thread never blocks on a healthy worker.
        let (jobs, rx) = sync_channel::<Job>(POOL_SLOTS + 8);
        let (back, slots) = sync_channel(POOL_SLOTS);
        let (back_block, blocks) = sync_channel(4);
        let stored = Arc::new(Stored::default());
        let counts = Arc::clone(&stored);
        let thread = std::thread::spawn(move || {
            run(&path, retention, &rx, &back, &back_block, &counts, &log)
        });
        Self {
            jobs,
            slots,
            blocks,
            stored,
            thread,
        }
    }

    /// Lets the queued jobs finish.
    pub fn stop(self) {
        drop(self.jobs);
        let _ = self.thread.join();
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn run(
    path: &std::path::Path,
    retention: Retention,
    rx: &Receiver<Job>,
    back: &SyncSender<Box<Snapshot>>,
    back_block: &SyncSender<Box<Block>>,
    counts: &Stored,
    log: &Mutex<Log>,
) {
    let say = |m: String| log.lock().unwrap().line(&m);
    let mut store = match Store::open(path, retention) {
        Ok(s) => Some(s),
        Err(e) => {
            say(format!("store unavailable, nothing is recorded: {e}"));
            None
        }
    };
    let mut retained: Option<Instant> = None;
    loop {
        let job = match rx.recv_timeout(RETAIN_EVERY) {
            Ok(j) => Some(j),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut inserted = false;
        match job {
            Some(Job::Incident {
                session_ms,
                ts_ms,
                tick_hz,
                snapshot,
                processes,
            }) => {
                let context = Context {
                    processes,
                    power: fa_win::power::read()
                        .map_or_else(|_| "unknown".into(), |p| format!("{:?}", p.source)),
                    probe_khz: snapshot.probes.last().map(|p| p.khz),
                };
                let result = store.as_mut().map(|s| {
                    let blob = encode(tick_hz, &snapshot, &context)?;
                    s.insert_incident(session_ms, ts_ms, &blob)?;
                    Ok::<_, fa_storage::Error>(blob.len())
                });
                match result {
                    Some(Ok(bytes)) => {
                        counts.incidents.fetch_add(1, Ordering::Relaxed);
                        say(format!(
                            "incident stored: {bytes} bytes, {} frames, {} probe samples",
                            snapshot.frames.len(),
                            snapshot.probes.len()
                        ));
                        inserted = true;
                    }
                    other => {
                        counts.failed.fetch_add(1, Ordering::Relaxed);
                        if let Some(Err(e)) = other {
                            say(format!("incident lost: {e}"));
                        }
                    }
                }
                let _ = back.try_send(snapshot);
            }
            Some(Job::Summary(s)) => {
                if let Some(Err(e)) = store
                    .as_mut()
                    .map(|st| st.insert_summary(&s.game, s.session_ms, s.ts_ms, &s.summary))
                {
                    say(format!("summary lost: {e}"));
                }
                inserted = true;
            }
            Some(Job::Series {
                series,
                ts_ms,
                tick_hz,
            }) => {
                if let Some(Err(e)) = store.as_mut().map(|st| {
                    let blob = encode_block(tick_hz, &series.block)?;
                    st.insert_frames(series.session_ms, ts_ms, &blob)
                }) {
                    say(format!(
                        "frametimes lost: {} frames: {e}",
                        series.block.frames.len()
                    ));
                }
                let _ = back_block.try_send(series.block);
                inserted = true;
            }
            None => {}
        }
        if inserted || retained.is_none_or(|t| t.elapsed() >= RETAIN_EVERY) {
            retained = Some(Instant::now());
            if let Some(Err(e)) = store.as_mut().map(|s| s.retain(unix_ms())) {
                say(format!("retention failed: {e}"));
            }
        }
    }
}
