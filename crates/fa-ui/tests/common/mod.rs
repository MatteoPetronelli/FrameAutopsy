//! A store with known sessions, written the way the collector writes it.
#![allow(dead_code)]

use fa_core::series::Recorder;
use fa_core::summary::Accumulator;
use fa_core::window::{Bucket, FrameRec, ProbeSample, Snapshot};
use fa_storage::{encode, encode_block, Context, Retention, Store};
use std::path::Path;

/// 1 tick = 0.1 us.
pub const HZ: u64 = 10_000_000;
const MS: u64 = HZ / 1000;

/// Writes a session of `n` frames around 6.9 ms with a stall every `stall` frames, and one incident per stall.
pub fn session(store: &mut Store, game: &str, start_ms: u64, n: u64, stall: u64) {
    session_with(store, game, start_ms, n, stall, false);
}

/// Same, but with `lost`, no context switch is recorded under the stalls, as when events are lost.
pub fn session_with(store: &mut Store, game: &str, start_ms: u64, n: u64, stall: u64, lost: bool) {
    let mut frames = Vec::new();
    let mut ts = 1_000 * HZ;
    for i in 0..n {
        let noise = (i.wrapping_mul(2_654_435_761) >> 7) % 9_000;
        let ft = if i % stall == stall - 1 {
            60 * MS + (i / stall % 4) * 20 * MS
        } else {
            64_944 + noise
        };
        ts += ft;
        frames.push(FrameRec { ts, frametime: ft });
    }
    let wall = |t: u64| start_ms + (t - 1_000 * HZ) / MS;
    let (mut rec, mut acc) = (Recorder::new(HZ), Accumulator::new(HZ));
    let mut period_end = 1_000 * HZ + 600 * HZ;
    let save = |store: &mut Store, b: &fa_core::series::Block| {
        let blob = encode_block(HZ, b).unwrap();
        store
            .insert_frames(start_ms, wall(b.start_ts), &blob)
            .unwrap();
    };
    for (i, f) in frames.iter().enumerate() {
        if let Some(b) = rec.push(*f) {
            save(store, &b);
            rec.recycle(b);
        }
        acc.push(f.frametime);
        if f.frametime > 50 * MS {
            acc.stutters += 1;
            incident(store, start_ms, wall(f.ts), &frames, i, lost);
        }
        if f.ts > period_end {
            period_end += 600 * HZ;
            let s = acc.take().unwrap();
            store
                .insert_summary(game, start_ms, wall(f.ts), &s)
                .unwrap();
        }
    }
    if let Some(s) = acc.take() {
        store.insert_summary(game, start_ms, wall(ts), &s).unwrap();
    }
    if let Some(b) = rec.finish() {
        save(store, &b);
    }
}

fn incident(
    store: &mut Store,
    session: u64,
    ts_ms: u64,
    frames: &[FrameRec],
    at: usize,
    lost: bool,
) {
    let t = frames[at].ts;
    let under = t - frames[at].frametime..t;
    let inside = |x: u64| x + 10 * HZ >= t && x <= t + 2 * HZ;
    let width = HZ / 100;
    let s = Snapshot {
        trigger_ts: t,
        spikes: 1,
        frames: frames.iter().filter(|f| inside(f.ts)).copied().collect(),
        buckets: ((t - 10 * HZ) / width..(t + 2 * HZ) / width)
            .map(|index| Bucket {
                index,
                cswitch: if lost && under.contains(&(index * width)) {
                    0
                } else {
                    350 + (index * 7919 % 180) as u32
                },
                dpc: 4,
                dpc_ticks: 2_000
                    + index * 104_729 % 5_000
                    + if index == t / width { 90_000 } else { 0 },
                dpc_max_ticks: 900,
                ..Bucket::default()
            })
            .collect(),
        probes: vec![ProbeSample {
            ts: t - HZ,
            cpu: 3,
            khz: 4_100_000,
        }],
    };
    let context = Context {
        processes: vec![(4, "System".into()), (812, "explorer.exe".into())],
        power: "ac".into(),
        probe_khz: Some(4_100_000),
    };
    let blob = encode(HZ, &s, &context).unwrap();
    store.insert_incident(session, ts_ms, &blob).unwrap();
}

pub fn open(path: &Path) -> Store {
    Store::open(path, Retention::default()).unwrap()
}
