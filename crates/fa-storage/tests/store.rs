use fa_core::series::Recorder;
use fa_core::summary::Accumulator;
use fa_core::window::{Bucket, FrameRec, ProbeSample, Snapshot};
use fa_storage::{
    decode, encode, encode_block, Context, Error, Retention, Store, SummaryRow, FORMAT_VERSION,
};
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
    let text = include_str!("frames.ts");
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

#[test]
fn a_summary_round_trips() {
    let dir = folder("summary");
    let mut store = Store::open(&dir.join("store.db"), Retention::default()).unwrap();
    let mut a = Accumulator::new(1_000_000);
    a.push(10_000);
    let s = a.take().unwrap();
    store.insert_summary("lab", 1, 2, &s).unwrap();
    assert_eq!(
        store.summaries().unwrap(),
        vec![SummaryRow {
            game: "lab".into(),
            session: 1,
            ts_ms: 2,
            summary: Some(s)
        }]
    );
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

#[test]
fn session_frametimes_round_trip_across_blocks_and_keep_gaps() {
    let dir = folder("frames");
    let mut store = Store::open(&dir.join("store.db"), Retention::default()).unwrap();
    let hz = 2_688_000_000u64;
    let all = snapshot().frames;
    let mut r = Recorder::with_block(hz, 400);
    let mut blocks = Vec::new();
    for (i, f) in all.iter().enumerate() {
        let mut f = *f;
        if i > 100 {
            f.ts += 10 * hz; // lost records: a hole of 10 s
        }
        if i == 101 {
            f.frametime = 10 * hz; // over the u32 range
        }
        if let Some(b) = r.push(f) {
            blocks.push(encode_block(hz, &b).unwrap());
            r.recycle(b);
        }
    }
    blocks.extend(r.finish().map(|b| encode_block(hz, &b).unwrap()));
    assert!(blocks.len() >= 2);
    for (i, b) in blocks.iter().enumerate() {
        store.insert_frames(5, i as u64, b).unwrap();
    }
    store.insert_frames(6, 0, &blocks[0]).unwrap();
    let got = store.frames(5).unwrap();
    assert_eq!(
        (got.tick_hz, got.unreadable, got.frames.len()),
        (hz, 0, all.len())
    );
    for (i, (g, f)) in got.frames.iter().zip(&all).enumerate() {
        let ts = f.ts + if i > 100 { 10 * hz } else { 0 };
        assert!(g.ts.abs_diff(ts) <= hz / 1_000_000 + 1, "frame {i}");
        if i == 101 {
            assert!(g.frametime_ns >= 10_000_000_000, "{}", g.frametime_ns);
        } else {
            let ns = (u128::from(f.frametime) * 1_000_000_000 / u128::from(hz)) as u64;
            assert_eq!(g.frametime_ns, ns);
        }
    }
    let bytes: usize = blocks.iter().map(Vec::len).sum();
    println!("{:.2} bytes per frame", bytes as f64 / all.len() as f64);
}

/// The store of lot 8: no `frames` table, version 0, one record of an even older layout.
fn version_0(path: &std::path::Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE sessions (id INTEGER PRIMARY KEY, game TEXT NOT NULL, session INTEGER NOT NULL,
             ts_ms INTEGER NOT NULL, size INTEGER NOT NULL, blob BLOB NOT NULL);
         CREATE TABLE incidents (id INTEGER PRIMARY KEY, session INTEGER NOT NULL, ts_ms INTEGER NOT NULL,
             size INTEGER NOT NULL, blob BLOB NOT NULL);
         INSERT INTO sessions VALUES (1, 'old', 7, 8, 1, x'00');
         INSERT INTO incidents VALUES (1, 7, 8, 1, x'00');",
    )
    .unwrap();
}

#[test]
fn a_version_0_store_is_completed_without_losing_a_record() {
    let path = folder("v0").join("store.db");
    version_0(&path);
    assert!(matches!(
        Store::open_read_only(&path),
        Err(Error::Version(0))
    ));
    let mut store = Store::open(&path, Retention::default()).unwrap();
    let mut a = Accumulator::new(1_000_000);
    a.push(10_000);
    let s = a.take().unwrap();
    store.insert_summary("new", 9, 10, &s).unwrap();
    let store = Store::open_read_only(&path).unwrap();
    let rows = store.summaries().unwrap();
    assert_eq!((rows[0].game.as_str(), rows[0].summary), ("old", None));
    assert_eq!((rows[1].game.as_str(), rows[1].summary), ("new", Some(s)));
    assert_eq!(store.incidents().unwrap().len(), 1);
    assert!(store.load(1).is_err());
    assert!(store.frames(7).unwrap().frames.is_empty());
}

#[test]
fn a_newer_store_is_refused_untouched() {
    let path = folder("newer").join("store.db");
    let v = FORMAT_VERSION + 1;
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", v).unwrap();
    let is_v = |r: Result<Store, Error>| matches!(r, Err(Error::Version(x)) if x == v);
    assert!(is_v(Store::open(&path, Retention::default())));
    assert!(is_v(Store::open_read_only(&path)));
    let tables: i64 = db
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn frametimes_follow_the_age_limit_and_share_the_cap_with_incidents() {
    let dir = folder("frames-retention");
    let day = 86_400_000;
    let mut store = Store::open(
        &dir.join("store.db"),
        Retention {
            max_bytes: 1 << 20,
            ..Retention::default()
        },
    )
    .unwrap();
    let count = |s: &Store| s.frames(1).unwrap().unreadable; // the blobs are junk on purpose
    for age in [31, 29] {
        store.insert_frames(1, (100 - age) * day, b"x").unwrap();
    }
    store.retain(100 * day).unwrap();
    assert_eq!(count(&store), 1);
    let blob: Vec<u8> = (0..40_000u64).map(|i| (i * 2_654_435_761) as u8).collect();
    for i in 0..50 {
        store.insert_frames(1, 90 * day + 2 * i, &blob).unwrap();
        store
            .insert_incident(1, 90 * day + 2 * i + 1, &blob)
            .unwrap();
    }
    store.retain(100 * day).unwrap();
    assert!(store.size_bytes().unwrap() <= 1 << 20);
    let (f, i) = (count(&store), store.incidents().unwrap().len());
    assert!(
        f.abs_diff(i) <= 1 && f > 5,
        "oldest first across both: {f} blocks, {i} incidents"
    );
}

/// Makes a folder read-only for the current user, the way `%ProgramData%\\FrameAutopsy` is, until dropped.
struct Locked(PathBuf);

impl Locked {
    fn new(dir: PathBuf) -> Self {
        let l = Self(dir);
        // Write data / add file, append / add folder.
        l.icacls(&["/deny", "*S-1-1-0:(OI)(CI)(WD,AD)"]);
        l
    }
    fn icacls(&self, args: &[&str]) {
        let ok = std::process::Command::new("icacls")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(ok.status.success(), "{ok:?}");
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        self.icacls(&["/remove:d", "*S-1-1-0"]);
    }
}

#[test]
fn a_reader_without_write_access_opens_a_closed_store_but_not_a_stale_wal() {
    let live = folder("ro-live").join("store.db");
    let mut store = Store::open(&live, Retention::default()).unwrap();
    store.insert_incident(1, 1, b"x").unwrap();
    assert_eq!(
        Store::open_read_only(&live)
            .unwrap()
            .incidents()
            .unwrap()
            .len(),
        1
    );

    let stale = folder("ro #1%");
    for s in ["store.db", "store.db-wal"] {
        std::fs::copy(live.with_file_name(s), stale.join(s)).unwrap();
    }
    let locked = Locked::new(stale.clone());
    assert!(matches!(
        Store::open_read_only(&stale.join("store.db")),
        Err(Error::NeedsCollector)
    ));
    drop(locked);

    drop(store); // a clean close removes -wal and -shm
    std::fs::remove_file(stale.join("store.db-wal")).unwrap();
    std::fs::copy(&live, stale.join("store.db")).unwrap();
    let _locked = Locked::new(stale.clone());
    let ro = Store::open_read_only(&stale.join("store.db")).unwrap();
    assert_eq!(ro.incidents().unwrap().len(), 1);
}
