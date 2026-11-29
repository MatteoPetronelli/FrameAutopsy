//! The collector's body: ETW observation of the baseline items, publication into the shared mapping, and the command
//! pipe. It never opens a process (no `OpenProcess`), and it does not refuse to run during a game (user decision
//! 2026-11-24): the matrix decides, per running game, whether the baseline observers may run at all.

use crate::config::{pipe_sddl, read_sid, shm_sddl};
use crate::log::Log;
use crate::overhead::Overhead;
use crate::status::*;
use fa_capture::capture::Capture;
use fa_capture::frames::FrameExtractor;
use fa_capture::modules::ModuleMap;
use fa_capture::processes::ProcessTable;
use fa_capture::record::{ColdRecord, HotRecord};
use fa_core::clock::Timebase;
use fa_core::command::{encode_reply, Command, IdTable, Reply};
use fa_core::matrix::{Item, Matrix};
use fa_probe::plan::running_games;
use fa_sync::layout::{FRAME_WORDS, PROBE_WORDS, STATUS_WORDS};
use fa_sync::shared::Publisher;
use fa_sync::spsc::{ring, Consumer};
use fa_win::etw::Session;
use fa_win::pipe::{PipeError, PipeServer};
use fa_win::{clock, console, procs, selfstat, windows};
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SHM_NAME: &str = r"Global\FrameAutopsy.Shm";
pub const PIPE_NAME: &str = "FrameAutopsy.Cmd";
pub const MUTEX_NAME: &str = r"Global\FrameAutopsy.Collector";
const LOG_CAP: u64 = 1 << 20;
const IO_TIMEOUT: Duration = Duration::from_secs(2);

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()))
        .join("FrameAutopsy")
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Default)]
struct Counters {
    frames: AtomicU64,
    cmd_ok: AtomicU64,
    cmd_rejected: AtomicU64,
}

/// One ETW session and the rings behind it; dropping it stops the observation.
struct Observer {
    /// Held for its `Drop`: ends the ETW session.
    _session: Session,
    hot: Consumer<HotRecord>,
    cold: Consumer<ColdRecord>,
    extractor: FrameExtractor,
    processes: ProcessTable,
    modules: ModuleMap,
    stats: std::sync::Arc<fa_capture::capture::SharedStats>,
    tsc: bool,
}

impl Observer {
    fn start() -> io::Result<Self> {
        let (hot_p, hot) = ring(1 << 16);
        let (cold_p, cold) = ring(1 << 16);
        let mut capture = Capture::new(hot_p, cold_p);
        let stats = capture.shared_stats();
        let session = Session::start(move |v| capture.on_event(v))?;
        let tsc = session.timebase() == Timebase::Tsc;
        let hz = if tsc {
            clock::Clock::new().hz()
        } else {
            clock::qpc_freq()
        };
        Ok(Self {
            _session: session,
            hot,
            cold,
            extractor: FrameExtractor::new(hz.get()),
            processes: ProcessTable::default(),
            modules: ModuleMap::new(true),
            stats,
            tsc,
        })
    }

    /// Drains both rings; returns the new frames as `(pid << 32) | frametime_ns`.
    fn drain(&mut self, out: &mut Vec<u64>, tick_ns: impl Fn(u64) -> u64) {
        while let Some(r) = self.hot.pop() {
            if let Some(f) = self.extractor.push(&r) {
                out.push((u64::from(f.pid) << 32) | tick_ns(f.frametime).min(u64::from(u32::MAX)));
            }
        }
        while let Some(r) = self.cold.pop() {
            self.processes.apply(&r);
            self.modules.apply(&r);
        }
    }
}

/// Baseline observers may run only if no running game forbids one of them (the matrix, with the user's overrides).
fn observation_allowed(matrix: &Matrix) -> io::Result<bool> {
    let list = procs::process_list()?;
    let names: std::collections::HashMap<u32, String> = list.iter().cloned().collect();
    let images: Vec<String> = list.into_iter().map(|(_, n)| n).collect();
    let wins: Vec<(String, String)> = windows::visible_windows()
        .into_iter()
        .filter_map(|w| names.get(&w.pid).map(|n| (n.clone(), w.class)))
        .collect();
    Ok(running_games(matrix, &images, &wins)
        .iter()
        .all(|(g, _)| Item::BASELINE.iter().all(|it| matrix.enabled(*g, *it))))
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("FrameAutopsy"))
}

/// The embedded matrix plus the user's overrides (untrusted; an unusable file is logged and ignored).
fn load_matrix(log: &Mutex<Log>) -> Matrix {
    let base = Matrix::embedded().expect("embedded matrix loads");
    let Some(path) = local_app_data().map(|d| d.join("overrides.toml")) else {
        return base;
    };
    match base.with_override_file(&path) {
        Ok(m) => m,
        Err(fa_core::matrix::OverrideError::File(fa_core::untrusted::UntrustedError::Io(
            io::ErrorKind::NotFound,
        ))) => base,
        Err(e) => {
            log.lock().unwrap().line(&format!("overrides ignored: {e}"));
            base
        }
    }
}

fn serve(
    server: PipeServer,
    table: Arc<Mutex<IdTable>>,
    counters: Arc<Counters>,
    stop: Arc<AtomicBool>,
    log: Arc<Mutex<Log>>,
    started: Instant,
) {
    while !stop.load(Ordering::Relaxed) {
        match server.accept(Duration::from_secs(1)) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                log.lock()
                    .unwrap()
                    .line(&format!("pipe accept failed: {e}"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        let pid = server.client_pid().unwrap_or(0);
        let reply = match server.read_message(IO_TIMEOUT) {
            Ok(body) => match table.lock().unwrap().handle(&body) {
                Ok(Command::GetStatus) => {
                    counters.cmd_ok.fetch_add(1, Ordering::Relaxed);
                    Some(Reply::Status {
                        pid: std::process::id(),
                        uptime_s: started.elapsed().as_secs(),
                        frames: counters.frames.load(Ordering::Relaxed),
                    })
                }
                Ok(other) => {
                    // Lot 7: parsed and validated, no effect yet (the effect arrives in lot 12).
                    counters.cmd_ok.fetch_add(1, Ordering::Relaxed);
                    log.lock().unwrap().line(&format!(
                        "client {pid}: {other:?} accepted, no effect in this lot"
                    ));
                    Some(Reply::Accepted)
                }
                Err(r) => {
                    counters.cmd_rejected.fetch_add(1, Ordering::Relaxed);
                    log.lock()
                        .unwrap()
                        .line(&format!("client {pid}: rejected ({r})"));
                    Some(Reply::Rejected {
                        reason: r.to_string(),
                    })
                }
            },
            Err(e) => {
                counters.cmd_rejected.fetch_add(1, Ordering::Relaxed);
                let why = match e {
                    PipeError::TooLarge(n) => format!("announced {n} bytes, over the cap"),
                    PipeError::Timeout => "timed out".to_string(),
                    PipeError::Closed => "closed early".to_string(),
                    PipeError::Os(e) => format!("os error {:?}", e.kind()),
                };
                log.lock()
                    .unwrap()
                    .line(&format!("client {pid}: dropped ({why})"));
                None
            }
        };
        if let Some(r) = reply {
            if let Err(e) = server.write_message(&encode_reply(&r), IO_TIMEOUT) {
                log.lock()
                    .unwrap()
                    .line(&format!("client {pid}: reply failed ({e:?})"));
            }
        }
        server.wait_client_done(Duration::from_secs(1));
        server.disconnect();
    }
}

/// Runs until Ctrl+C or until the task is ended. Returns an error only for start-up failures.
pub fn run(data: &Path) -> io::Result<()> {
    let log = Arc::new(Mutex::new(Log::new(data, LOG_CAP)));
    let sid = read_sid(data).map_err(|e| {
        log.lock().unwrap().line(&format!("refusing to start: {e}"));
        io::Error::other(e)
    })?;
    let mut publisher = Publisher::create(SHM_NAME, &shm_sddl(&sid))?;
    let server = PipeServer::create(PIPE_NAME, &pipe_sddl(&sid))?;
    let salt = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let table = Arc::new(Mutex::new(IdTable::new([], salt)));
    let counters = Arc::new(Counters::default());
    let stop = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let _ = console::install_ctrl_c();

    let pipe_thread = {
        let (t, c, s, l) = (table.clone(), counters.clone(), stop.clone(), log.clone());
        std::thread::spawn(move || serve(server, t, c, s, l, started))
    };

    // The health baseline is untrusted input: a bad file only means "no baseline".
    let baseline_ok = local_app_data()
        .map(|d| fa_probe::store::read_baseline(&d.join("health").join("baseline.json")))
        .is_some_and(|r| match r {
            Ok(_) => true,
            Err(e) => {
                log.lock().unwrap().line(&format!("baseline ignored: {e}"));
                false
            }
        });
    log.lock()
        .unwrap()
        .line(&format!("collector started, pid {}", std::process::id()));

    let tick_hz = clock::Clock::new().hz().get();
    let tick_ns = move |t: u64| (u128::from(t) * 1_000_000_000 / u128::from(tick_hz)) as u64;
    let mut observer: Option<Observer> = None;
    let mut frames_ring = [0u64; FRAME_WORDS];
    let mut total = 0u64;
    let mut batch = Vec::new();
    // Instant is time since boot: right after logon "60 s ago" can underflow (a panic seen on 2026-11-26).
    let long_ago = || {
        Instant::now()
            .checked_sub(Duration::from_secs(60))
            .unwrap_or_else(Instant::now)
    };
    let (mut last_check, mut last_pub) = (long_ago(), Instant::now());
    let mut dirty = false;
    let mut overhead = Overhead::default();
    let mut last_own = long_ago();

    while !console::ctrl_c_requested() {
        if last_check.elapsed() >= Duration::from_secs(2) {
            last_check = Instant::now();
            let matrix = load_matrix(&log);
            let want = observation_allowed(&matrix).unwrap_or(false);
            if want && observer.is_none() {
                match Observer::start() {
                    Ok(o) => {
                        log.lock().unwrap().line("observation started");
                        observer = Some(o);
                    }
                    Err(e) => log
                        .lock()
                        .unwrap()
                        .line(&format!("observation failed to start: {e}")),
                }
            } else if !want && observer.is_some() {
                observer = None;
                log.lock()
                    .unwrap()
                    .line("observation stopped: a running game forbids a baseline item");
            }
        }
        if let Some(o) = observer.as_mut() {
            batch.clear();
            o.drain(&mut batch, tick_ns);
            for f in &batch {
                frames_ring[1 + (total as usize) % (FRAME_WORDS - 1)] = *f;
                total += 1;
                dirty = true;
            }
            counters.frames.store(total, Ordering::Relaxed);
        }
        if last_own.elapsed() >= Duration::from_secs(1) {
            last_own = Instant::now();
            if let Ok(u) = selfstat::own_usage() {
                overhead.sample(u.cpu_100ns, u.private_bytes);
            }
        }
        if last_pub.elapsed() >= Duration::from_millis(100) {
            last_pub = Instant::now();
            if dirty {
                frames_ring[0] = total;
                publisher.writer.write_frames(&frames_ring);
                dirty = false;
            }
            let mut w = [0u64; STATUS_WORDS];
            w[HEARTBEAT_MS] = unix_ms();
            w[PID] = u64::from(std::process::id());
            w[UPTIME_S] = started.elapsed().as_secs();
            w[FRAMES] = total;
            if let Some(o) = &observer {
                let s = o.stats.snapshot();
                w[HOT_DROPPED] = s.hot_dropped;
                w[COLD_DROPPED] = s.cold_dropped;
                w[EVENTS] = s.events;
                w[TSC] = u64::from(o.tsc);
                w[OBSERVING] = 1;
            }
            w[CMD_OK] = counters.cmd_ok.load(Ordering::Relaxed);
            w[CMD_REJECTED] = counters.cmd_rejected.load(Ordering::Relaxed);
            w[CPU_PERMILLE] = overhead.cpu_permille();
            w[PRIVATE_KIB] = overhead.private_kib();
            w[PRIVATE_PEAK_KIB] = overhead.peak_kib();
            w[BASELINE_OK] = u64::from(baseline_ok);
            publisher.writer.write_status(&w);
            let mut p = [0u64; PROBE_WORDS];
            p[0] = u64::from(baseline_ok);
            publisher.writer.write_probes(&p);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(observer);
    stop.store(true, Ordering::Relaxed);
    let _ = pipe_thread.join();
    log.lock().unwrap().line("collector stopped");
    Ok(())
}
