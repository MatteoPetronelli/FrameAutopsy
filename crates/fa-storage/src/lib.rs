//! Incident store (lot 8): SQLite (WAL) with MessagePack + zstd blobs, bounded retention. No `unsafe` of our own.
//! Written only by the collector's worker. List columns (session, time, size) sit next to the blobs so a reader can
//! list without decoding.
#![forbid(unsafe_code)]

use fa_core::series::{Block, Point};
use fa_core::summary::Summary;
use fa_core::window::{Bucket, FrameRec, ProbeSample, Snapshot};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const ZSTD_LEVEL: i32 = 3;
/// `PRAGMA user_version` of the store. 0 is a store of lot 8, without `frames`.
pub const FORMAT_VERSION: i64 = 1;
const DAY_MS: u64 = 86_400_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("encoding: {0}")]
    Encode(#[from] rmp_serde::encode::Error),
    #[error("decoding: {0}")]
    Decode(#[from] rmp_serde::decode::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("corrupt record")]
    Corrupt,
    #[error("store format version {0}, this build reads {FORMAT_VERSION}")]
    Version(i64),
    /// A `-wal` without its `-shm`: only the collector can recover it.
    #[error("the store was left open: start the collector once")]
    NeedsCollector,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug)]
pub struct Retention {
    pub max_age_ms: u64,
    pub max_bytes: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            max_age_ms: 30 * DAY_MS,
            max_bytes: 2 * 1024 * 1024 * 1024,
        }
    }
}

/// What the collector knows about the system when an incident closes. Names and PIDs only, no handle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub processes: Vec<(u32, String)>,
    pub power: String,
    pub probe_khz: Option<u32>,
}

/// One stored incident, as serialized.
#[derive(Serialize, Deserialize)]
struct Record {
    tick_hz: u64,
    trigger_ts: u64,
    spikes: u32,
    /// Delta between consecutive frame timestamps (plain deltas: the delta-of-delta stage saved 3 %, under the 5 % bar).
    ts: Vec<u64>,
    /// `frametime - (ts - previous ts)` per frame: zero with a single swap chain.
    residual: Vec<i64>,
    buckets: Vec<Bucket>,
    probes: Vec<ProbeSample>,
    context: Context,
}

/// A decoded incident.
#[derive(Debug, PartialEq)]
pub struct Incident {
    pub tick_hz: u64,
    pub trigger_ts: u64,
    pub spikes: u32,
    pub frames: Vec<FrameRec>,
    pub buckets: Vec<Bucket>,
    pub probes: Vec<ProbeSample>,
    pub context: Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    /// Start of the game session, Unix ms.
    pub session: u64,
    pub ts_ms: u64,
    pub size: u64,
}

pub fn encode(tick_hz: u64, s: &Snapshot, context: &Context) -> Result<Vec<u8>> {
    let mut prev = 0u64;
    let (mut ts, mut residual) = (Vec::new(), Vec::new());
    for f in &s.frames {
        let delta = f.ts.wrapping_sub(prev);
        prev = f.ts;
        ts.push(delta);
        residual.push(f.frametime.wrapping_sub(delta) as i64);
    }
    let record = Record {
        tick_hz,
        trigger_ts: s.trigger_ts,
        spikes: s.spikes,
        ts,
        residual,
        buckets: s.buckets.clone(),
        probes: s.probes.clone(),
        context: context.clone(),
    };
    Ok(zstd::encode_all(
        &rmp_serde::to_vec(&record)?[..],
        ZSTD_LEVEL,
    )?)
}

pub fn decode(blob: &[u8]) -> Result<Incident> {
    let r: Record = rmp_serde::from_slice(&zstd::decode_all(blob)?)?;
    if r.ts.len() != r.residual.len() {
        return Err(Error::Corrupt);
    }
    let mut prev = 0u64;
    let frames =
        r.ts.iter()
            .zip(&r.residual)
            .map(|(&delta, &res)| {
                prev = prev.wrapping_add(delta);
                FrameRec {
                    ts: prev,
                    frametime: delta.wrapping_add(res as u64),
                }
            })
            .collect();
    Ok(Incident {
        tick_hz: r.tick_hz,
        trigger_ts: r.trigger_ts,
        spikes: r.spikes,
        frames,
        buckets: r.buckets,
        probes: r.probes,
        context: r.context,
    })
}

/// One stored frametime block, as serialized. Raw bytes: plain `u32` then zstd was the best measured (decisions.md, lot 9).
#[derive(Serialize, Deserialize)]
struct BlockRecord {
    tick_hz: u64,
    start_ts: u64,
    /// `frametime_ns` of every frame, little-endian `u32`.
    frametimes: Vec<u8>,
    /// Interval since the previous frame minus the frametime, in us, little-endian `i32`: about zero with a single swap
    /// chain and no lost record.
    residuals: Vec<u8>,
}

/// One decoded frame of a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionFrame {
    pub ts: u64,
    pub frametime_ns: u64,
}

/// The decoded frametimes of a session, oldest first.
#[derive(Debug, Default, PartialEq)]
pub struct SessionFrames {
    pub tick_hz: u64,
    pub frames: Vec<SessionFrame>,
    /// Blocks that could not be decoded.
    pub unreadable: usize,
}

/// One 10-minute summary of a session.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryRow {
    pub game: String,
    /// Start of the game session, Unix ms.
    pub session: u64,
    /// End of the period, Unix ms.
    pub ts_ms: u64,
    /// `None` when the record cannot be decoded.
    pub summary: Option<Summary>,
}

pub fn encode_block(tick_hz: u64, b: &Block) -> Result<Vec<u8>> {
    let mut prev = 0u32;
    let (mut frametimes, mut residuals) = (Vec::new(), Vec::new());
    for p in &b.frames {
        let interval = p.at_us.wrapping_sub(prev);
        prev = p.at_us;
        frametimes.extend(p.frametime_ns.to_le_bytes());
        residuals.extend(interval.wrapping_sub(p.frametime_ns / 1000).to_le_bytes());
    }
    let record = BlockRecord {
        tick_hz,
        start_ts: b.start_ts,
        frametimes,
        residuals,
    };
    let mut raw = Vec::new();
    let mut s =
        rmp_serde::Serializer::new(&mut raw).with_bytes(rmp_serde::config::BytesMode::ForceAll);
    record.serialize(&mut s)?;
    Ok(zstd::encode_all(&raw[..], ZSTD_LEVEL)?)
}

/// `(tick rate, frames)` of one block.
pub fn decode_block(blob: &[u8]) -> Result<(u64, Vec<SessionFrame>)> {
    let r: BlockRecord = rmp_serde::from_slice(&zstd::decode_all(blob)?)?;
    if r.tick_hz == 0
        || r.frametimes.len() != r.residuals.len()
        || !r.frametimes.len().is_multiple_of(4)
    {
        return Err(Error::Corrupt);
    }
    let words = |b: &[u8]| -> Vec<u32> {
        b.chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    };
    let mut at = 0u32;
    let frames = words(&r.frametimes)
        .into_iter()
        .zip(words(&r.residuals))
        .map(|(ns, residual)| {
            let p = Point {
                at_us: at.wrapping_add(residual).wrapping_add(ns / 1000),
                frametime_ns: ns,
            };
            // A saturated frametime (over 4.29 s) is read from the interval instead.
            let interval_ns = u64::from(p.at_us.wrapping_sub(at)) * 1000;
            at = p.at_us;
            SessionFrame {
                ts: r.start_ts.saturating_add(
                    (u128::from(p.at_us) * u128::from(r.tick_hz) / 1_000_000) as u64,
                ),
                frametime_ns: if ns == u32::MAX {
                    interval_ns.max(u64::from(ns))
                } else {
                    u64::from(ns)
                },
            }
        })
        .collect();
    Ok((r.tick_hz, frames))
}

/// `file:` URI of a path, for the flags that SQLite only takes there.
fn uri(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    let p = p
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    format!("file:///{}", p.trim_start_matches('/'))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.to_owned().into_os_string();
    p.push(suffix);
    p.into()
}

fn version(db: &Connection) -> rusqlite::Result<i64> {
    db.pragma_query_value(None, "user_version", |r| r.get(0))
}

pub struct Store {
    db: Connection,
    path: PathBuf,
    retention: Retention,
}

impl Store {
    /// For the collector, the only writer. A store of version 0 is completed in place; a newer one is refused untouched.
    pub fn open(path: &Path, retention: Retention) -> Result<Self> {
        let db = Connection::open(path)?;
        let v = version(&db)?;
        if !(0..=FORMAT_VERSION).contains(&v) {
            return Err(Error::Version(v));
        }
        // `auto_vacuum` only takes effect before the first table is created.
        db.execute_batch(
            "PRAGMA auto_vacuum = INCREMENTAL;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS sessions (id INTEGER PRIMARY KEY, game TEXT NOT NULL, session INTEGER NOT NULL,
                 ts_ms INTEGER NOT NULL, size INTEGER NOT NULL, blob BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS incidents (id INTEGER PRIMARY KEY, session INTEGER NOT NULL,
                 ts_ms INTEGER NOT NULL, size INTEGER NOT NULL, blob BLOB NOT NULL);
             CREATE INDEX IF NOT EXISTS incidents_ts ON incidents (ts_ms);
             CREATE TABLE IF NOT EXISTS probes (id INTEGER PRIMARY KEY, session INTEGER NOT NULL,
                 ts_ms INTEGER NOT NULL, size INTEGER NOT NULL, blob BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS frames (id INTEGER PRIMARY KEY, session INTEGER NOT NULL,
                 ts_ms INTEGER NOT NULL, size INTEGER NOT NULL, blob BLOB NOT NULL);
             CREATE INDEX IF NOT EXISTS frames_session ON frames (session, ts_ms);
             CREATE TABLE IF NOT EXISTS health_checks (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL,
                 size INTEGER NOT NULL, blob BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS experiments (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL,
                 size INTEGER NOT NULL, blob BLOB NOT NULL);",
        )?;
        db.pragma_update(None, "user_version", FORMAT_VERSION)?;
        Ok(Self {
            db,
            path: path.to_owned(),
            retention,
        })
    }

    /// For a reader: never creates nor writes. Without `-wal` and `-shm` a standard user cannot open the store normally
    /// (SQLite would create a `-shm` in the admin-only folder): it is then opened as immutable. Keep the store open
    /// only for the time of a read, the collector may start writing.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
        let normal =
            Connection::open_with_flags(path, flags).and_then(|db| Ok((version(&db)?, db)));
        let (v, db) = match normal {
            Ok(ok) => ok,
            Err(e) if e.sqlite_error_code() != Some(rusqlite::ErrorCode::CannotOpen) => {
                return Err(e.into())
            }
            Err(_) if with_suffix(path, "-wal").exists() => return Err(Error::NeedsCollector),
            Err(_) => {
                let db = Connection::open_with_flags(
                    uri(path) + "?immutable=1",
                    flags | OpenFlags::SQLITE_OPEN_URI,
                )?;
                (version(&db)?, db)
            }
        };
        if v != FORMAT_VERSION {
            return Err(Error::Version(v));
        }
        Ok(Self {
            db,
            path: path.to_owned(),
            retention: Retention::default(),
        })
    }

    pub fn insert_incident(&mut self, session: u64, ts_ms: u64, blob: &[u8]) -> Result<()> {
        self.db.execute(
            "INSERT INTO incidents (session, ts_ms, size, blob) VALUES (?1, ?2, ?3, ?4)",
            params![session as i64, ts_ms as i64, blob.len() as i64, blob],
        )?;
        Ok(())
    }

    pub fn insert_summary(
        &mut self,
        game: &str,
        session: u64,
        ts_ms: u64,
        summary: &Summary,
    ) -> Result<()> {
        let blob = zstd::encode_all(&rmp_serde::to_vec(summary)?[..], ZSTD_LEVEL)?;
        self.db.execute(
            "INSERT INTO sessions (game, session, ts_ms, size, blob) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![game, session as i64, ts_ms as i64, blob.len() as i64, blob],
        )?;
        Ok(())
    }

    pub fn insert_frames(&mut self, session: u64, ts_ms: u64, blob: &[u8]) -> Result<()> {
        self.db.execute(
            "INSERT INTO frames (session, ts_ms, size, blob) VALUES (?1, ?2, ?3, ?4)",
            params![session as i64, ts_ms as i64, blob.len() as i64, blob],
        )?;
        Ok(())
    }

    /// Every frametime recorded for a session. Blocks of another tick rate than the first one are unreadable.
    pub fn frames(&self, session: u64) -> Result<SessionFrames> {
        let mut q = self
            .db
            .prepare("SELECT blob FROM frames WHERE session = ?1 ORDER BY ts_ms, id")?;
        let rows = q.query_map([session as i64], |r| r.get::<_, Vec<u8>>(0))?;
        let mut out = SessionFrames::default();
        for blob in rows {
            match decode_block(&blob?) {
                Ok((hz, frames)) if out.tick_hz == 0 || out.tick_hz == hz => {
                    out.tick_hz = hz;
                    out.frames.extend(frames);
                }
                _ => out.unreadable += 1,
            }
        }
        Ok(out)
    }

    pub fn incidents(&self) -> Result<Vec<Entry>> {
        let mut q = self
            .db
            .prepare("SELECT id, session, ts_ms, size FROM incidents ORDER BY ts_ms, id")?;
        let rows = q.query_map([], |r| {
            Ok(Entry {
                id: r.get(0)?,
                session: r.get::<_, i64>(1)? as u64,
                ts_ms: r.get::<_, i64>(2)? as u64,
                size: r.get::<_, i64>(3)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn load(&self, id: i64) -> Result<Incident> {
        let blob: Vec<u8> =
            self.db
                .query_row("SELECT blob FROM incidents WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?;
        decode(&blob)
    }

    pub fn summaries(&self) -> Result<Vec<SummaryRow>> {
        let mut q = self
            .db
            .prepare("SELECT game, session, ts_ms, blob FROM sessions ORDER BY ts_ms, id")?;
        let rows = q.query_map([], |r| {
            Ok(SummaryRow {
                game: r.get(0)?,
                session: r.get::<_, i64>(1)? as u64,
                ts_ms: r.get::<_, i64>(2)? as u64,
                summary: zstd::decode_all(&r.get::<_, Vec<u8>>(3)?[..])
                    .ok()
                    .and_then(|b| rmp_serde::from_slice(&b).ok()),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Database pages plus the WAL file.
    pub fn size_bytes(&self) -> Result<u64> {
        let pragma = |name| {
            self.db
                .pragma_query_value(None, name, |r| r.get::<_, i64>(0))
        };
        let wal = std::fs::metadata(with_suffix(&self.path, "-wal")).map_or(0, |m| m.len());
        Ok((pragma("page_count")? * pragma("page_size")?) as u64 + wal)
    }

    fn compact(&self) -> Result<()> {
        // `incremental_vacuum` frees one page per step: run the statement to its end.
        let mut q = self.db.prepare("PRAGMA incremental_vacuum")?;
        let mut rows = q.query([])?;
        while rows.next()?.is_some() {}
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Deletes what is older than the age limit, then the oldest incidents and frametimes until the store is under the size cap.
    pub fn retain(&mut self, now_ms: u64) -> Result<()> {
        let oldest = now_ms.saturating_sub(self.retention.max_age_ms) as i64;
        for table in ["incidents", "frames", "sessions", "probes"] {
            self.db
                .execute(&format!("DELETE FROM {table} WHERE ts_ms < ?1"), [oldest])?;
        }
        // Empty the WAL first: its pages are not data, and counting them would delete too much.
        self.compact()?;
        loop {
            let size = self.size_bytes()?;
            if size <= self.retention.max_bytes {
                return Ok(());
            }
            // Oldest first, just enough rows to cover the excess (blob sizes under-count pages, hence the loop).
            let mut excess = (size - self.retention.max_bytes) as i64;
            let mut victims = Vec::new();
            {
                let mut q = self.db.prepare(
                    "SELECT 'incidents', id, size, ts_ms FROM incidents
                     UNION ALL SELECT 'frames', id, size, ts_ms FROM frames ORDER BY ts_ms, id",
                )?;
                let mut rows = q.query([])?;
                while excess > 0 {
                    let Some(r) = rows.next()? else { break };
                    victims.push((r.get::<_, String>(0)?, r.get::<_, i64>(1)?));
                    excess -= r.get::<_, i64>(2)?;
                }
            }
            if victims.is_empty() {
                return self.compact();
            }
            let tx = self.db.transaction()?;
            for (table, id) in victims {
                tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
            }
            tx.commit()?;
            self.compact()?;
        }
    }
}
