//! Incident store (lot 8): SQLite (WAL) with MessagePack + zstd blobs, bounded retention. No `unsafe` of our own.
//! Written only by the collector's worker. List columns (session, time, size) sit next to the blobs so a reader can
//! list without decoding.
#![forbid(unsafe_code)]

pub mod codec;

use fa_core::summary::Summary;
use fa_core::window::{Bucket, FrameRec, ProbeSample, Snapshot};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const ZSTD_LEVEL: i32 = 3;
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
    /// Frame timestamps through [`codec::encode_timestamps`].
    #[serde(with = "serde_bytes")]
    ts: Vec<u8>,
    /// `frametime - (ts - previous ts)` per frame: zero with a single swap chain.
    #[serde(with = "serde_bytes")]
    residual: Vec<u8>,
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
    let ts: Vec<u64> = s.frames.iter().map(|f| f.ts).collect();
    let mut prev = 0u64;
    let residual = codec::encode_signed(s.frames.iter().map(|f| {
        let delta = f.ts.wrapping_sub(prev);
        prev = f.ts;
        f.frametime.wrapping_sub(delta) as i64
    }));
    let record = Record {
        tick_hz,
        trigger_ts: s.trigger_ts,
        spikes: s.spikes,
        ts: codec::encode_timestamps(&ts),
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
    let ts = codec::decode_timestamps(&r.ts).ok_or(Error::Corrupt)?;
    let residual = codec::decode_signed(&r.residual).ok_or(Error::Corrupt)?;
    if ts.len() != residual.len() {
        return Err(Error::Corrupt);
    }
    let mut prev = 0u64;
    let frames = ts
        .iter()
        .zip(residual)
        .map(|(&t, res)| {
            let delta = t.wrapping_sub(prev);
            prev = t;
            FrameRec {
                ts: t,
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

/// Compressed bytes of an incident's frame timestamps with the delta-of-delta stage and with plain deltas
/// (SIMD-01 recheck on real records).
pub fn timestamp_stage_bytes(frames: &[FrameRec]) -> Result<(usize, usize)> {
    let ts: Vec<u64> = frames.iter().map(|f| f.ts).collect();
    let deltas: Vec<u64> = ts.windows(2).map(|w| w[1] - w[0]).collect();
    let z = |b: &[u8]| zstd::encode_all(b, ZSTD_LEVEL).map(|v| v.len());
    Ok((
        z(&codec::encode_timestamps(&ts))?,
        z(&rmp_serde::to_vec(&deltas)?)?,
    ))
}

pub struct Store {
    db: Connection,
    path: PathBuf,
    retention: Retention,
}

impl Store {
    pub fn open(path: &Path, retention: Retention) -> Result<Self> {
        let db = Connection::open(path)?;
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
             CREATE TABLE IF NOT EXISTS health_checks (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL,
                 size INTEGER NOT NULL, blob BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS experiments (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL,
                 size INTEGER NOT NULL, blob BLOB NOT NULL);",
        )?;
        Ok(Self {
            db,
            path: path.to_owned(),
            retention,
        })
    }

    /// For a reader: never creates nor writes.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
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

    pub fn summaries(&self) -> Result<Vec<(String, Summary)>> {
        let mut q = self
            .db
            .prepare("SELECT game, blob FROM sessions ORDER BY ts_ms, id")?;
        let rows = q.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        rows.map(|r| {
            let (game, blob) = r?;
            Ok((game, rmp_serde::from_slice(&zstd::decode_all(&blob[..])?)?))
        })
        .collect()
    }

    /// Database pages plus the WAL file.
    pub fn size_bytes(&self) -> Result<u64> {
        let pragma = |name| {
            self.db
                .pragma_query_value(None, name, |r| r.get::<_, i64>(0))
        };
        let mut wal = self.path.clone().into_os_string();
        wal.push("-wal");
        let wal = std::fs::metadata(wal).map_or(0, |m| m.len());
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

    /// Deletes what is older than the age limit, then the oldest incidents until the store is under the size cap.
    pub fn retain(&mut self, now_ms: u64) -> Result<()> {
        let oldest = now_ms.saturating_sub(self.retention.max_age_ms) as i64;
        for table in ["incidents", "sessions", "probes"] {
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
                let mut q = self
                    .db
                    .prepare("SELECT id, size FROM incidents ORDER BY ts_ms, id")?;
                let mut rows = q.query([])?;
                while excess > 0 {
                    let Some(r) = rows.next()? else { break };
                    victims.push(r.get::<_, i64>(0)?);
                    excess -= r.get::<_, i64>(1)?;
                }
            }
            if victims.is_empty() {
                return self.compact();
            }
            let tx = self.db.transaction()?;
            for id in victims {
                tx.execute("DELETE FROM incidents WHERE id = ?1", [id])?;
            }
            tx.commit()?;
            self.compact()?;
        }
    }
}
