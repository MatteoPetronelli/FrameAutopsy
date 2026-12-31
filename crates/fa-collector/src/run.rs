//! The collector's body: ETW observation of the baseline items, publication into the shared mapping, and the command
//! pipe. It never opens a process (no `OpenProcess`), and it does not refuse to run during a game (user decision
//! 2026-11-24): the matrix decides, per running game, whether the baseline observers may run at all.

use crate::analysis::{probes_allowed, Analysis};
use crate::config::read_options;
use crate::config::{pipe_sddl, read_sid, shm_sddl};
use crate::log::Log;
use crate::overhead::Overhead;
use crate::pace::Pace;
use crate::probes::Probes;
use crate::status::*;
use crate::worker::{Job, Worker};
use fa_capture::capture::Capture;
use fa_capture::frames::FrameExtractor;
use fa_capture::modules::ModuleMap;
use fa_capture::processes::ProcessTable;
use fa_capture::record::{ColdRecord, HotRecord, ProcessKind};
use fa_core::clock::Timebase;
use fa_core::command::{encode_reply, Command, IdTable, Reply};
use fa_core::matrix::GameId;
use fa_core::matrix::{Item, Matrix};
use fa_probe::plan::running_games;
use fa_storage::Retention;
use fa_sync::layout::{FRAME_WORDS, PROBE_WORDS, STATUS_WORDS};
use fa_sync::shared::Publisher;
use fa_sync::spsc::{ring, Consumer};
use fa_win::etw::{Losses, Session};
use fa_win::pipe::{PipeError, PipeServer};
use fa_win::windows::WindowInfo;
use fa_win::{clock, console, procs, selfstat, windows};
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{
    sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    /// Its `Drop` ends the ETW session.
    session: Session,
    /// What ETW lost, refreshed with the 2 s check.
    losses: Losses,
    /// A process started or stopped, or events were lost, since the process list was read.
    processes_changed: bool,
    hot: Consumer<HotRecord>,
    cold: Consumer<ColdRecord>,
    extractor: FrameExtractor,
    processes: ProcessTable,
    modules: ModuleMap,
    stats: std::sync::Arc<fa_capture::capture::SharedStats>,
    tsc: bool,
    hz: u64,
}

impl Observer {
    fn start() -> io::Result<Self> {
        // 4 MiB: 1.3 s of the busiest play measured (97 000 events/s). ETW holds the rest; 8 MiB broke the memory budget.
        let (hot_p, hot) = ring(1 << 17);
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
            session,
            losses: Losses::default(),
            processes_changed: true,
            hot,
            cold,
            extractor: FrameExtractor::new(hz.get()),
            processes: ProcessTable::default(),
            modules: ModuleMap::new(true),
            stats,
            tsc,
            hz: hz.get(),
        })
    }

    /// Drains both rings into the analysis; returns the new frames as `(pid << 32) | frametime_ns`.
    fn drain(&mut self, analysis: &mut Analysis, out: &mut Vec<u64>, tick_ns: impl Fn(u64) -> u64) {
        // Cold first: a context switch needs the thread that was just started.
        while let Some(r) = self.cold.pop() {
            self.processes_changed |= matches!(
                r,
                ColdRecord::Process {
                    kind: ProcessKind::Start | ProcessKind::Stop,
                    ..
                }
            );
            self.processes.apply(&r);
            self.modules.apply(&r);
            analysis.cold(&r);
        }
        while let Some(r) = self.hot.pop() {
            analysis.hot(&r);
            if let Some(f) = self.extractor.push(&r) {
                analysis.frame(&f);
                out.push((u64::from(f.pid) << 32) | tick_ns(f.frametime).min(u64::from(u32::MAX)));
            }
        }
    }
}

impl Drop for Observer {
    /// Runs before the session closes (the fields drop after this).
    fn drop(&mut self) {
        self.stats.stop_waiting();
    }
}

struct Running {
    /// No running game forbids a baseline observer (the matrix, with the user's overrides).
    allowed: bool,
    /// Every running game allows the in-game probes.
    probes: bool,
    /// `(pid, name)` to follow: the matrix games, and `fa.exe` for the Lab.
    games: Vec<(u32, String)>,
}

/// The process list is the main fixed cost of the loop (about 8 ms): ETW says when it changed. The age covers a process
/// event that was lost.
const LIST_MAX_AGE: Duration = Duration::from_secs(30);

fn list_is_stale(observing: bool, changed: bool, age: Option<Duration>) -> bool {
    !observing || changed || age.is_none_or(|a| a >= LIST_MAX_AGE)
}

/// `windows` is read at each check: the window that identifies Minecraft appears long after its process.
fn running(matrix: &Matrix, list: &[(u32, String)], windows: &[WindowInfo]) -> Running {
    let names: std::collections::HashMap<u32, String> = list.iter().cloned().collect();
    let images: Vec<String> = list.iter().map(|(_, n)| n.clone()).collect();
    let wins: Vec<(String, String)> = windows
        .iter()
        .filter_map(|w| names.get(&w.pid).map(|n| (n.clone(), w.class.clone())))
        .collect();
    let ids: Vec<GameId> = running_games(matrix, &images, &wins)
        .into_iter()
        .map(|(g, _)| g)
        .collect();
    let mut games = Vec::new();
    for (pid, name) in &names {
        let own_windows: Vec<(String, String)> = windows
            .iter()
            .filter(|w| w.pid == *pid)
            .map(|w| (name.clone(), w.class.clone()))
            .collect();
        if let Some((g, _)) =
            running_games(matrix, std::slice::from_ref(name), &own_windows).first()
        {
            games.push((*pid, matrix.game(*g).name.clone()));
        } else if name.eq_ignore_ascii_case("fa.exe") {
            games.push((*pid, "lab".into()));
        }
    }
    games.sort_unstable();
    let allowed = ids
        .iter()
        .all(|g| Item::BASELINE.iter().all(|it| matrix.enabled(*g, *it)));
    Running {
        allowed,
        probes: probes_allowed(true, matrix, &ids),
        games,
    }
}

/// What the analysis thread tells the survey thread.
#[derive(Default)]
struct Ask {
    observing: AtomicBool,
    processes_changed: AtomicBool,
}

const SURVEY_EVERY: Duration = Duration::from_secs(2);

/// The slow work of the collector (matrix file, process and window lists, log writes), away from the analysis thread: a
/// disk or a lock that is late there would fill the rings. Sends `None` when the processes cannot be listed; ends when
/// the analysis thread drops its end of `lines`.
fn survey(
    ask: &Ask,
    lines: &Receiver<String>,
    found: &SyncSender<Option<Running>>,
    log: &Mutex<Log>,
) {
    let mut list: Option<(Instant, Vec<(u32, String)>)> = None;
    let mut next = Instant::now();
    loop {
        match lines.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(l) => {
                log.lock().unwrap().line(&l);
                // A stream of lines must not hold the survey back.
                if Instant::now() < next {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        next = Instant::now() + SURVEY_EVERY;
        let matrix = load_matrix(log);
        // Cleared before the read: a process that starts meanwhile asks for another one.
        let changed = ask.processes_changed.swap(false, Ordering::Relaxed);
        if list_is_stale(
            ask.observing.load(Ordering::Relaxed),
            changed,
            list.as_ref().map(|(at, _)| at.elapsed()),
        ) {
            list = procs::process_list().ok().map(|l| (Instant::now(), l));
        }
        let running = list
            .as_ref()
            .map(|(_, l)| running(&matrix, l, &windows::visible_windows()));
        // Full: the analysis thread is late, it gets the next one.
        let _ = found.try_send(running);
    }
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
    let mut last_pub = Instant::now();
    let mut dirty = false;
    let options = read_options(data);
    let mut retention = Retention::default();
    if let Some(days) = options.retention_days {
        retention.max_age_ms = days.saturating_mul(86_400_000);
    }
    if let Some(mb) = options.store_cap_mb {
        retention.max_bytes = mb.saturating_mul(1 << 20);
    }
    let worker = Worker::start(data.join("store.db"), retention, log.clone());
    let cpus: Vec<(u32, u32)> = fa_win::topology::read()
        .map(|t| t.cpus.iter().map(|c| (c.index, c.core)).collect())
        .unwrap_or_default();
    let probes = options.probes.then(|| Probes::start(log.clone()));
    let mut probing = false;
    let mut analysis: Option<Analysis> = None;
    let mut last_probe_plan = Instant::now();
    let mut dropped_jobs = 0u64;
    let mut lost_logged = 0u64;
    let mut overhead = Overhead::default();
    let mut etw_overhead = Overhead::default();
    let mut last_own = long_ago();

    let ask = Arc::new(Ask::default());
    let (lines, lines_rx) = sync_channel::<String>(256);
    let (found_tx, found) = sync_channel(1);
    let survey_thread = {
        let (a, l) = (ask.clone(), log.clone());
        std::thread::spawn(move || survey(&a, &lines_rx, &found_tx, &l))
    };
    // Never waits: a line is dropped when the disk is far behind.
    let say = |l: String| {
        let _ = lines.try_send(l);
    };
    let mut pace = Pace::new(Instant::now());

    while !console::ctrl_c_requested() {
        let news = match found.try_recv() {
            Ok(g) => Some(g),
            Err(TryRecvError::Empty) => None,
            // Nobody checks the matrix any more: stop observing.
            Err(TryRecvError::Disconnected) => Some(None),
        };
        if let Some(games) = news {
            let want = games.as_ref().is_some_and(|g| g.allowed);
            if want && observer.is_none() {
                match Observer::start() {
                    Ok(o) => {
                        say("observation started".into());
                        analysis = Some(Analysis::new(o.hz, 0));
                        observer = Some(o);
                    }
                    Err(e) => say(format!("observation failed to start: {e}")),
                }
            } else if !want && observer.is_some() {
                observer = None;
                // Nothing observed next to a game that forbids it is kept.
                analysis = None;
                say("observation stopped: a running game forbids a baseline item".into());
            }
            ask.observing.store(observer.is_some(), Ordering::Relaxed);
            pace.step("observation");
            if let Some(o) = &mut observer {
                if let Ok(l) = o.session.losses() {
                    if l != o.losses {
                        o.processes_changed = true;
                        say(format!(
                            "ETW lost {} events and {} buffers so far, {} notices",
                            l.events_lost,
                            l.log_buffers_lost + l.realtime_buffers_lost,
                            o.stats.snapshot().loss_notices
                        ));
                    }
                    o.losses = l;
                }
            }
            pace.step("ETW losses");
            probing = options.probes && games.as_ref().is_some_and(|g| g.probes);
            if let (Some(a), Some(g)) = (analysis.as_mut(), games) {
                let now = unix_ms();
                let mut summaries = a.set_games(&g.games, now);
                summaries.extend(a.due_summaries(now));
                for s in summaries {
                    let _ = worker.jobs.try_send(Job::Summary(s));
                }
                if a.lost_frames() < lost_logged {
                    lost_logged = 0; // a new analysis counts from zero
                }
                if a.lost_frames() > lost_logged {
                    lost_logged = a.lost_frames();
                    say(format!(
                        "frametimes: {lost_logged} frames not recorded, the worker is late"
                    ));
                }
            }
        }
        if let (Some(o), Some(a)) = (observer.as_mut(), analysis.as_mut()) {
            while let Ok(slot) = worker.slots.try_recv() {
                a.pool.recycle(slot);
            }
            while let Ok(b) = worker.blocks.try_recv() {
                a.recycle_block(b);
            }
            batch.clear();
            pace.step("jobs");
            o.drain(a, &mut batch, tick_ns);
            if o.processes_changed {
                o.processes_changed = false;
                ask.processes_changed.store(true, Ordering::Relaxed);
            }
            if let Some(late) = pace.drained() {
                say(late);
            }
            if let Some(p) = &probes {
                while let Ok((cpu, khz)) = p.samples.try_recv() {
                    a.probe(cpu, khz);
                }
                if last_probe_plan.elapsed() >= Duration::from_secs(1) {
                    last_probe_plan = Instant::now();
                    let mask = a.probe_mask(&cpus);
                    p.mask
                        .store(if probing { mask } else { 0 }, Ordering::Relaxed);
                }
            }
            let (hz, now_ts, now_ms) = (o.hz, a.last_ts, unix_ms());
            let age_ms = |ts: u64| {
                (u128::from(now_ts.saturating_sub(ts)) * 1000 / u128::from(hz.max(1))) as u64
            };
            let series: Vec<_> = a.take_series().collect();
            for s in series {
                let job = Job::Series {
                    ts_ms: now_ms.saturating_sub(age_ms(s.block.start_ts)),
                    tick_hz: hz,
                    series: s,
                };
                if let Err(
                    TrySendError::Full(Job::Series { series, .. })
                    | TrySendError::Disconnected(Job::Series { series, .. }),
                ) = worker.jobs.try_send(job)
                {
                    say(format!(
                        "frametimes lost: {} frames, the worker is late",
                        series.block.frames.len()
                    ));
                    a.recycle_block(series.block);
                }
            }
            let mut taken = Vec::new();
            a.take_closed(|session_ms, s| taken.push((session_ms, s)));
            for (session_ms, snapshot) in taken {
                let job = Job::Incident {
                    session_ms,
                    ts_ms: now_ms.saturating_sub(age_ms(snapshot.trigger_ts)),
                    tick_hz: hz,
                    snapshot,
                    processes: o.processes.list(),
                };
                if let Err(e) = worker.jobs.try_send(job) {
                    dropped_jobs += 1;
                    if let TrySendError::Full(Job::Incident { snapshot, .. })
                    | TrySendError::Disconnected(Job::Incident { snapshot, .. }) = e
                    {
                        a.pool.recycle(snapshot);
                    }
                }
                say(format!("thread map: {} threads", a.threads.len()));
            }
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
            if let Some(o) = &observer {
                etw_overhead.sample(o.stats.snapshot().cpu_100ns, 0);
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
                w[FRAMES_DROPPED] = s.frames_dropped;
                w[LONGEST_WAIT_US] = s.longest_wait_us;
                w[ETW_EVENTS_LOST] = u64::from(o.losses.events_lost);
                w[ETW_BUFFERS_LOST] = u64::from(o.losses.log_buffers_lost)
                    + u64::from(o.losses.realtime_buffers_lost);
                w[EVENTS] = s.events;
                w[TSC] = u64::from(o.tsc);
                w[OBSERVING] = 1;
            }
            let dropped = dropped_jobs
                + worker.stored.failed.load(Ordering::Relaxed)
                + analysis.as_ref().map_or(0, |a| a.pool.dropped);
            w[INCIDENTS] = worker.stored.incidents.load(Ordering::Relaxed) << 32
                | dropped.min(u64::from(u32::MAX));
            w[CMD_OK] = counters.cmd_ok.load(Ordering::Relaxed);
            w[CMD_REJECTED] = counters.cmd_rejected.load(Ordering::Relaxed);
            w[CPU_PERMILLE] = overhead.cpu_permille();
            w[ETW_CPU_PERMILLE] = etw_overhead.cpu_permille();
            w[PRIVATE_KIB] = overhead.private_kib();
            w[PRIVATE_PEAK_KIB] = overhead.peak_kib();
            w[BASELINE_OK] = u64::from(baseline_ok);
            publisher.writer.write_status(&w);
            let mut p = [0u64; PROBE_WORDS];
            p[0] = u64::from(baseline_ok);
            publisher.writer.write_probes(&p);
        }
        // No probe while nothing is observed.
        if observer.is_none() {
            pace = Pace::new(Instant::now()); // nothing to drain, so nothing is late
            if let Some(p) = &probes {
                p.mask.store(0, Ordering::Relaxed);
            }
        }
        pace.step("publication");
        std::thread::sleep(Duration::from_millis(20));
        pace.step("sleep");
    }
    drop(observer);
    drop(lines);
    let _ = survey_thread.join();
    if let Some(p) = probes {
        p.stop();
    }
    worker.stop();
    stop.store(true, Ordering::Relaxed);
    let _ = pipe_thread.join();
    log.lock().unwrap().line("collector stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_list_is_read_again_when_it_may_have_changed() {
        let young = Some(Duration::from_secs(2));
        assert!(!list_is_stale(true, false, young));
        assert!(list_is_stale(true, true, young));
        assert!(list_is_stale(false, false, young), "no process events");
        assert!(list_is_stale(true, false, Some(LIST_MAX_AGE)));
        assert!(list_is_stale(true, false, None), "never read, or failed");
    }

    #[test]
    fn the_survey_answers_writes_the_lines_and_ends_with_the_analysis() {
        let d = std::env::temp_dir().join(format!("fa-survey-{}", std::process::id()));
        let log = Mutex::new(Log::new(&d, 1 << 20));
        let (lines, lines_rx) = sync_channel(4);
        let (found_tx, found) = sync_channel(1);
        std::thread::scope(|s| {
            let (ask, log) = (Ask::default(), &log);
            s.spawn(move || survey(&ask, &lines_rx, &found_tx, log));
            let first = found.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(first.is_some(), "the processes are listed at once");
            lines.send("a line".into()).unwrap();
            drop(lines);
            assert!(
                found.recv_timeout(Duration::from_secs(20)).is_err(),
                "disconnected: the thread ended"
            );
        });
        let text = std::fs::read_to_string(d.join("logs/collector.log")).unwrap();
        assert!(text.contains("a line"), "{text}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_game_window_that_appears_later_is_found_with_the_same_process_list() {
        let m = Matrix::embedded().unwrap();
        let list = [(4, "System".to_owned()), (77, "javaw.exe".to_owned())];
        let before = running(&m, &list, &[]);
        assert!(before.games.is_empty() && before.allowed);
        let window = WindowInfo {
            pid: 77,
            title: "Minecraft".into(),
            class: "GLFW30".into(),
        };
        let after = running(&m, &list, &[window]);
        assert_eq!(after.games.len(), 1);
        assert_eq!(after.games[0].0, 77);
    }
}
