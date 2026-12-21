use fa_core::summary::Accumulator;
use fa_core::window::{Bucket, FrameRec, ProbeSample, Snapshot};
use fa_storage::{codec, decode, encode, Context, Retention, Store};
use std::path::PathBuf;

/// A fresh folder per test; removed at the start so a failed run stays inspectable.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fa-storage-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Frame timestamps of one real capture, with kernel series shaped like the target's (10 ms buckets).
fn snapshot() -> Snapshot {
    let text = include_str!("../../../lab/fixtures/snapshots/ours-lab1.ts");
    let ts: Vec<u64> = text.lines().map(|l| l.parse().unwrap()).collect();
    let mut frames: Vec<FrameRec> = ts
        .windows(2)
        .map(|w| FrameRec {
            ts: w[1],
            frametime: w[1] - w[0],
        })
        .collect();
    // A second swap chain makes one frametime differ from the timestamp delta.
    frames[10].frametime += 7;
    let width = 26_880_000;
    Snapshot {
        trigger_ts: ts[ts.len() / 2],
        spikes: 2,
        frames,
        buckets: (0..1200u64)
            .map(|i| Bucket {
                index: ts[0] / width + i,
                cswitch: 300 + (i * 7919 % 211) as u32,
                dpc: (i * 31 % 17) as u32,
                dpc_ticks: i * 104_729 % 90_000,
                dpc_max_ticks: i * 7_907 % 20_000,
                dpc_max_routine: 0xffff_f804_319c_1140 + i % 5 * 64,
                ..Bucket::default()
            })
            .collect(),
        probes: vec![ProbeSample {
            ts: ts[0],
            cpu: 3,
            khz: 4_100_000,
        }],
    }
}

fn context() -> Context {
    Context {
        processes: vec![(1, "explorer.exe".into()), (2, "fa.exe".into())],
        power: "ac".into(),
        probe_khz: Some(4_100_000),
    }
}

#[test]
fn a_snapshot_round_trips_through_the_store() {
    let dir = folder("roundtrip");
    let (s, c) = (snapshot(), context());
    let mut store = Store::open(&dir.join("store.db"), Retention::default()).unwrap();
    let blob = encode(2_688_000_000, &s, &c).unwrap();
    store.insert_incident(5, 1000, &blob).unwrap();
    let entry = store.incidents().unwrap()[0];
    assert_eq!(
        (entry.session, entry.ts_ms, entry.size),
        (5, 1000, blob.len() as u64)
    );
    let got = store.load(entry.id).unwrap();
    assert_eq!(got, decode(&blob).unwrap());
    assert_eq!(
        (got.tick_hz, got.trigger_ts, got.spikes),
        (2_688_000_000, s.trigger_ts, 2)
    );
    assert_eq!(
        (got.frames, got.buckets, got.probes, got.context),
        (s.frames, s.buckets, s.probes, c)
    );
}

/// Task 4.1: what the delta-of-delta stage saves on the whole record, not only on the timestamp stream.
#[test]
fn record_size_report() {
    let s = snapshot();
    let ts: Vec<u64> = s.frames.iter().map(|f| f.ts).collect();
    let deltas: Vec<u64> = ts.windows(2).map(|w| w[1] - w[0]).collect();
    let z = |b: &[u8]| zstd::encode_all(b, 3).unwrap().len();
    let whole = encode(2_688_000_000, &s, &context()).unwrap().len();
    let dod = z(&codec::encode_timestamps(&ts));
    let delta = z(&rmp_serde::to_vec(&deltas).unwrap());
    println!("record {whole} bytes; timestamps alone: dod {dod}, delta {delta}");
}

#[test]
fn a_summary_round_trips() {
    let dir = folder("summary");
    let mut store = Store::open(&dir.join("store.db"), Retention::default()).unwrap();
    let mut a = Accumulator::new(1_000_000);
    a.push(10_000);
    let s = a.take().unwrap();
    store.insert_summary("lab", 1, 2, &s).unwrap();
    assert_eq!(store.summaries().unwrap(), vec![("lab".to_string(), s)]);
}

#[test]
fn old_incidents_go_even_under_the_cap() {
    let dir = folder("age");
    let mut store = Store::open(&dir.join("store.db"), Retention::default()).unwrap();
    let day = 86_400_000;
    for age in [31, 29] {
        store.insert_incident(1, (100 - age) * day, b"x").unwrap();
    }
    store.retain(100 * day).unwrap();
    let left: Vec<u64> = store.incidents().unwrap().iter().map(|e| e.ts_ms).collect();
    assert_eq!(left, vec![71 * day]);
}

/// Inserts `n` incompressible blobs, applying retention like the worker does, and checks the cap and the order.
fn cap_test(name: &str, cap: u64, blob_len: usize, n: u64, every: u64) {
    let dir = folder(name);
    let mut store = Store::open(
        &dir.join("store.db"),
        Retention {
            max_bytes: cap,
            ..Retention::default()
        },
    )
    .unwrap();
    let blob: Vec<u8> = (0..blob_len).map(|i| (i * 2_654_435_761) as u8).collect();
    for i in 0..n {
        store.insert_incident(1, i, &blob).unwrap();
        if i % every == every - 1 {
            store.retain(n).unwrap();
        }
    }
    store.retain(n).unwrap();
    let size = store.size_bytes().unwrap();
    let left = store.incidents().unwrap();
    println!("cap {cap}: {size} bytes, {} of {n} kept", left.len());
    assert!(size <= cap, "{size} > {cap}");
    assert_eq!(left.last().unwrap().ts_ms, n - 1);
    assert_eq!(
        left[0].ts_ms,
        n - left.len() as u64,
        "the oldest went first"
    );
    assert!(
        left.len() as u64 * blob_len as u64 > cap / 2,
        "not over-pruned"
    );
    // Task 4.4: the store folder holds the database and its WAL files, no raw trace.
    drop(store);
    let files: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(files.iter().all(|f| f.starts_with("store.db")), "{files:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_size_cap_deletes_the_oldest_first() {
    cap_test("cap", 1 << 20, 40_000, 100, 7);
}

/// The full 2 GB run of task 4.2: `cargo test --release -p fa-storage -- --ignored --nocapture`.
#[test]
#[ignore = "writes more than 2 GB to the temp folder"]
fn the_default_2_gb_cap_holds() {
    cap_test("full", 2 << 30, 4 << 20, 700, 50);
}
