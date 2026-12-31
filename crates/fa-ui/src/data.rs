//! Loading: a worker thread reads the store and the health reports, so the window never waits for the disk. The store is
//! opened for each request only (see `Store::open_read_only`).

use chrono::{Local, TimeZone};
use fa_core::health::{fr_num, read_baseline};
use fa_core::health_text::render_fr;
use fa_core::summary::{Accumulator, Summary};
use fa_storage::{Context, Entry, Error, SessionFrames, Store, SummaryRow, FORMAT_VERSION};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Lows over a whole session. Ten-minute summaries cannot be combined into them: they need the frametimes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lows {
    Pending,
    /// No frametime was recorded.
    Missing,
    Known(Summary),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub game: String,
    /// Start, Unix ms: also the id of the session.
    pub session: u64,
    pub end_ms: u64,
    pub periods: Vec<SummaryRow>,
    pub incidents: usize,
    pub lows: Lows,
}

pub fn date(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(|ms| Local.timestamp_millis_opt(ms).single())
        .map_or("date inconnue".into(), |d| {
            d.format("%d/%m/%Y %H:%M").to_string()
        })
}

pub fn duration(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        _ => format!("{} h {:02}", s / 3600, s % 3600 / 60),
    }
}

/// The power source as the collector writes it, in French.
pub fn power(source: &str) -> &'static str {
    match source.to_ascii_lowercase().as_str() {
        "ac" => "secteur",
        "battery" => "batterie",
        _ => "inconnue",
    }
}

impl SessionRow {
    /// Average FPS of the readable summaries.
    pub fn avg_fps(&self) -> Option<f64> {
        let read = || self.periods.iter().filter_map(|p| p.summary);
        let frames: f64 = read().map(|s| s.frames as f64).sum();
        let seconds: f64 = read().map(|s| s.frames as f64 / s.avg_fps).sum();
        (seconds > 0.0).then(|| frames / seconds)
    }

    pub const COLUMNS: [&'static str; 7] = [
        "Date",
        "Jeu",
        "Durée",
        "FPS moyens",
        "1 % low",
        "0,1 % low",
        "Incidents",
    ];

    pub fn cells(&self) -> [String; 7] {
        let low = |f: fn(&Summary) -> f64| match &self.lows {
            Lows::Pending => "calcul…".into(),
            Lows::Missing => "non enregistré".into(),
            Lows::Known(s) => fr_num(f(s), 1),
        };
        let avg = match &self.lows {
            Lows::Known(s) => Some(s.avg_fps),
            _ => self.avg_fps(),
        };
        [
            date(self.session),
            self.game.clone(),
            duration(self.end_ms.saturating_sub(self.session)),
            avg.map_or("illisible".into(), |v| fr_num(v, 1)),
            low(|s| s.low1_fps),
            low(|s| s.low01_fps),
            self.incidents.to_string(),
        ]
    }
}

/// One row per session, newest first. A session with incidents but no summary yet (stopped before 10 minutes by a crash)
/// is listed too.
pub fn sessions(summaries: Vec<SummaryRow>, incidents: &[Entry]) -> Vec<SessionRow> {
    let mut rows: BTreeMap<u64, SessionRow> = BTreeMap::new();
    let empty = |game: String, session: u64| SessionRow {
        game,
        session,
        end_ms: session,
        periods: Vec::new(),
        incidents: 0,
        lows: Lows::Pending,
    };
    for p in summaries {
        let r = rows
            .entry(p.session)
            .or_insert_with(|| empty(p.game.clone(), p.session));
        r.end_ms = r.end_ms.max(p.ts_ms);
        r.periods.push(p);
    }
    for i in incidents {
        let r = rows
            .entry(i.session)
            .or_insert_with(|| empty("jeu inconnu".into(), i.session));
        r.end_ms = r.end_ms.max(i.ts_ms);
        r.incidents += 1;
    }
    rows.into_values().rev().collect()
}

pub fn lows(f: &SessionFrames) -> Lows {
    let mut a = Accumulator::new(1_000_000_000);
    for x in &f.frames {
        a.push(x.frametime_ns);
    }
    a.take().map_or(Lows::Missing, Lows::Known)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub id: i64,
    pub ts_ms: u64,
    /// Seconds since the start of the timeline.
    pub at_s: f64,
    /// `None` when the incident cannot be decoded.
    pub worst_ms: Option<f64>,
    pub spikes: u32,
    /// The long frame covers lost events: see `fa_core::hole`.
    pub uncertain: bool,
}

/// A session and its timeline. `xs` in seconds, `ys` in ms.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionView {
    pub row: SessionRow,
    pub xs: Vec<f64>,
    pub ys: Vec<f32>,
    pub markers: Vec<Marker>,
    /// `[seconds, GHz]`, only when the in-game probes were on.
    pub probes: Vec<[f64; 2]>,
    pub unreadable: usize,
}

impl SessionView {
    /// The stored figures include the uncertain frames and are not recomputed: to show next to them.
    pub fn warning(&self) -> Option<String> {
        let n = self.markers.iter().filter(|m| m.uncertain).count();
        (n > 0).then(|| {
            format!(
                "Attention : {n} incident(s) à la mesure incertaine. Les saccades et les 1 % et 0,1 % low peuvent compter de fausses images."
            )
        })
    }
}

/// Shown with an uncertain incident.
pub const UNCERTAIN: &str = "Mesure incertaine : des événements manquent sous une image longue de cet incident, qui peut donc être fausse. Un vrai blocage de tout le système laisse la même trace.";

#[derive(Clone, Debug, PartialEq)]
pub struct IncidentView {
    pub id: i64,
    pub game: String,
    pub session: u64,
    pub ts_ms: u64,
    pub spikes: u32,
    pub worst_ms: f64,
    pub uncertain: bool,
    /// `[seconds from the trigger, ms]`.
    pub frames: Vec<[f64; 2]>,
    /// Kernel activity per 10 ms: French name and `[seconds from the trigger, value]`.
    pub series: Vec<(&'static str, Vec<[f64; 2]>)>,
    pub probes: Vec<[f64; 2]>,
    pub context: Context,
}

fn seconds(ts: u64, origin: u64, hz: u64) -> f64 {
    (i128::from(ts) - i128::from(origin)) as f64 / hz.max(1) as f64
}

fn message(e: &Error, path: &Path) -> String {
    match e {
        _ if !path.exists() => {
            "Aucune donnée : le collecteur n'a encore rien enregistré. Installez-le avec « fa install ».".into()
        }
        Error::Version(v) if *v > FORMAT_VERSION => format!(
            "Version incompatible : les données sont au format {v}, cette version lit le format {FORMAT_VERSION}. Mettez FrameAutopsy à jour."
        ),
        Error::Version(v) => format!(
            "Version incompatible : les données sont à l'ancien format {v}. Relancez « fa install » : le collecteur les met à niveau sans rien supprimer."
        ),
        Error::NeedsCollector => {
            "Le collecteur s'est arrêté pendant une écriture. Relancez-le une fois pour relire les données.".into()
        }
        e => format!("Lecture impossible : {e}"),
    }
}

pub struct Reader {
    pub store: PathBuf,
    pub health: PathBuf,
}

impl Default for Reader {
    fn default() -> Self {
        let dir = |var: &str| {
            PathBuf::from(std::env::var_os(var).unwrap_or_default()).join("FrameAutopsy")
        };
        Self {
            store: dir("ProgramData").join("store.db"),
            health: dir("LOCALAPPDATA").join("health"),
        }
    }
}

impl Reader {
    fn read<T>(&self, f: impl FnOnce(&Store) -> Result<T, Error>) -> Result<T, String> {
        Store::open_read_only(&self.store)
            .and_then(|s| f(&s))
            .map_err(|e| message(&e, &self.store))
    }

    pub fn sessions(&self) -> Result<Vec<SessionRow>, String> {
        self.read(|s| Ok(sessions(s.summaries()?, &s.incidents()?)))
    }

    pub fn lows(&self, session: u64) -> Result<Lows, String> {
        self.read(|s| Ok(lows(&s.frames(session)?)))
    }

    pub fn session(&self, session: u64) -> Result<SessionView, String> {
        self.read(|s| {
            let entries: Vec<Entry> = s
                .incidents()?
                .into_iter()
                .filter(|e| e.session == session)
                .collect();
            let periods = s
                .summaries()?
                .into_iter()
                .filter(|p| p.session == session)
                .collect();
            let Some(mut row) = sessions(periods, &entries).pop() else {
                return Err(Error::Corrupt);
            };
            let f = s.frames(session)?;
            row.lows = lows(&f);
            let origin = f.frames.first().map(|x| x.ts);
            let mut last = 0.0f64;
            let xs = f
                .frames
                .iter()
                .map(|x| {
                    // Never back in time, even with a corrupt block: the decimation relies on it.
                    last = last.max(seconds(x.ts, origin.unwrap_or(0), f.tick_hz));
                    last
                })
                .collect();
            let mut probes = Vec::new();
            let markers = entries
                .iter()
                .map(|e| {
                    let i = s.load(e.id).ok();
                    let on_line = i
                        .as_ref()
                        .zip(origin)
                        .filter(|(i, _)| i.tick_hz == f.tick_hz);
                    if let Some((i, o)) = on_line {
                        probes.extend(
                            i.probes
                                .iter()
                                .map(|p| [seconds(p.ts, o, i.tick_hz), f64::from(p.khz) / 1e6]),
                        );
                    }
                    Marker {
                        id: e.id,
                        ts_ms: e.ts_ms,
                        at_s: on_line
                            .map_or(e.ts_ms.saturating_sub(session) as f64 / 1000.0, |(i, o)| {
                                seconds(i.trigger_ts, o, i.tick_hz)
                            }),
                        worst_ms: i.as_ref().map(worst_ms),
                        spikes: i.as_ref().map_or(0, |i| i.spikes),
                        uncertain: i.as_ref().is_some_and(is_uncertain),
                    }
                })
                .collect();
            Ok(SessionView {
                row,
                xs,
                ys: f
                    .frames
                    .iter()
                    .map(|x| (x.frametime_ns as f64 / 1e6) as f32)
                    .collect(),
                markers,
                probes,
                unreadable: f.unreadable,
            })
        })
    }

    pub fn incident(&self, id: i64) -> Result<IncidentView, String> {
        self.read(|s| {
            let entry = s
                .incidents()?
                .into_iter()
                .find(|e| e.id == id)
                .ok_or(Error::Corrupt)?;
            let game = s
                .summaries()?
                .into_iter()
                .find(|p| p.session == entry.session)
                .map_or("jeu inconnu".into(), |p| p.game);
            Ok(incident_view(entry, game, &s.load(id)?))
        })
    }

    /// The reports of `fa check`, newest first (the names are UTC stamps).
    pub fn reports(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(&self.health)
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter(|p| p.file_stem().is_some_and(|s| s != "baseline"))
            .collect();
        out.sort();
        out.reverse();
        out
    }
}

fn is_uncertain(i: &fa_storage::Incident) -> bool {
    fa_core::hole::uncertain(i.tick_hz, i.trigger_ts, &i.frames, &i.buckets)
}

fn worst_ms(i: &fa_storage::Incident) -> f64 {
    let worst = i.frames.iter().map(|f| f.frametime).max().unwrap_or(0);
    worst as f64 * 1000.0 / i.tick_hz.max(1) as f64
}

pub fn incident_view(entry: Entry, game: String, i: &fa_storage::Incident) -> IncidentView {
    let hz = i.tick_hz.max(1);
    let ms = |ticks: u64| ticks as f64 * 1000.0 / hz as f64;
    let width = (hz / 100).max(1);
    let find = |index: u64| {
        i.buckets
            .binary_search_by_key(&index, |b| b.index)
            .map_or(fa_core::window::Bucket::default(), |k| i.buckets[k])
    };
    // A slice without event is not stored: it is a zero, not a hole. A snapshot spans 12 s, more is a corrupt record.
    let first = i.buckets.first().map_or(0, |b| b.index);
    let end = i.buckets.last().map_or(0, |b| b.index.saturating_add(1));
    let end = end.min(first.saturating_add(1300));
    let series = |f: &dyn Fn(fa_core::window::Bucket) -> f64| -> Vec<[f64; 2]> {
        (first..end)
            .map(|index| {
                [
                    seconds(index.saturating_mul(width), i.trigger_ts, hz),
                    f(find(index)),
                ]
            })
            .collect()
    };
    IncidentView {
        id: entry.id,
        game,
        session: entry.session,
        ts_ms: entry.ts_ms,
        spikes: i.spikes,
        worst_ms: worst_ms(i),
        uncertain: is_uncertain(i),
        frames: i
            .frames
            .iter()
            .map(|f| [seconds(f.ts, i.trigger_ts, hz), ms(f.frametime)])
            .collect(),
        series: vec![
            (
                "DPC et ISR : temps par tranche de 10 ms (ms)",
                series(&|b| ms(b.dpc_ticks)),
            ),
            (
                "DPC ou ISR le plus long (ms)",
                series(&|b| ms(b.dpc_max_ticks)),
            ),
            (
                "Changements de contexte par tranche de 10 ms",
                series(&|b| f64::from(b.cswitch)),
            ),
            (
                "Opérations disque par tranche de 10 ms",
                series(&|b| f64::from(b.disk_ops)),
            ),
            (
                "Données disque par tranche de 10 ms (Mio)",
                series(&|b| b.disk_bytes as f64 / f64::from(1 << 20)),
            ),
        ],
        probes: i
            .probes
            .iter()
            .map(|p| [seconds(p.ts, i.trigger_ts, hz), f64::from(p.khz) / 1e6])
            .collect(),
        context: i.context.clone(),
    }
}

pub enum Request {
    Sessions,
    Session(u64),
    Incident(i64),
    Reports,
    Report(PathBuf),
}

pub enum Reply {
    Sessions(Result<Vec<SessionRow>, String>),
    Lows(u64, Lows),
    Session(u64, Result<Box<SessionView>, String>),
    Incident(i64, Result<Box<IncidentView>, String>),
    Reports(Vec<PathBuf>),
    Report(PathBuf, Result<String, String>),
}

/// Starts the worker. `wake` runs after each reply. The thread ends when the sender is dropped.
pub fn start(
    reader: Reader,
    wake: impl Fn() + Send + 'static,
) -> (Sender<Request>, Receiver<Reply>) {
    let (tx, requests) = channel();
    let (replies, rx) = channel();
    std::thread::spawn(move || {
        // The lows of the list are computed one session at a time, between requests.
        let mut todo: VecDeque<u64> = VecDeque::new();
        loop {
            let request = if todo.is_empty() {
                requests.recv().ok()
            } else {
                match requests.try_recv() {
                    Ok(r) => Some(r),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        if let Some(s) = todo.pop_front() {
                            let l = reader.lows(s).unwrap_or(Lows::Missing);
                            if replies.send(Reply::Lows(s, l)).is_err() {
                                return;
                            }
                            wake();
                        }
                        continue;
                    }
                }
            };
            let reply = match request {
                None => return,
                Some(Request::Sessions) => {
                    let rows = reader.sessions();
                    todo = rows.iter().flatten().map(|r| r.session).collect();
                    Reply::Sessions(rows)
                }
                Some(Request::Session(s)) => Reply::Session(s, reader.session(s).map(Box::new)),
                Some(Request::Incident(i)) => Reply::Incident(i, reader.incident(i).map(Box::new)),
                Some(Request::Reports) => Reply::Reports(reader.reports()),
                Some(Request::Report(p)) => {
                    // Untrusted input: size cap, no link, strict schema.
                    let text = read_baseline(&p).map(|r| render_fr(&r)).map_err(|e| {
                        format!("Bilan illisible ({e}). Relancez « fa check » pour en créer un.")
                    });
                    Reply::Report(p, text)
                }
            };
            if replies.send(reply).is_err() {
                return;
            }
            wake();
        }
    });
    (tx, rx)
}
