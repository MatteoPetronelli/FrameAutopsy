//! Throwaway spike of lot 9, group 1. `watch DB SECONDS`: read-only opens as the current user, one line per change.
//! `size CSV...`: stored bytes per frame of `fa capture` frametimes, plain against delta.

use rusqlite::{Connection, OpenFlags};
use std::time::{Duration, Instant};

const BLOCK: usize = 131_072;

fn try_open(db: &str, immutable: bool) -> String {
    let run = || -> rusqlite::Result<String> {
        let ro = OpenFlags::SQLITE_OPEN_READ_ONLY;
        let c = if immutable {
            let uri = format!("file:/{}?immutable=1", db.replace('\\', "/"));
            Connection::open_with_flags(uri, ro | OpenFlags::SQLITE_OPEN_URI)?
        } else {
            Connection::open_with_flags(db, ro)?
        };
        c.query_row(
            "SELECT (SELECT count(*) FROM sessions), (SELECT count(*) FROM incidents), (SELECT coalesce(sum(length(blob)),0) FROM incidents)",
            [],
            |r| Ok(format!("OK sessions={} incidents={} bytes={}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
        )
    };
    run().unwrap_or_else(|e| format!("ERR {e}"))
}

fn watch(db: &str, seconds: u64) {
    let start = Instant::now();
    let mut last = String::new();
    loop {
        let has = |s: &str| std::path::Path::new(&format!("{db}{s}")).exists();
        let line = format!(
            "wal={} shm={} | ro: {} | immutable: {}",
            has("-wal"),
            has("-shm"),
            try_open(db, false),
            try_open(db, true)
        );
        if line != last {
            println!("{:6.1}s {line}", start.elapsed().as_secs_f64());
            last = line;
        }
        if start.elapsed() >= Duration::from_secs(seconds) {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn frametimes(path: &str) -> Vec<u32> {
    let text = std::fs::read_to_string(path).expect("csv");
    let hz: f64 = text
        .split("tick_hz=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .expect("tick_hz");
    text.lines()
        .skip(2)
        .filter_map(|l| l.split(',').nth(5)?.parse::<f64>().ok())
        .map(|t| (t * 1e9 / hz) as u32)
        .collect()
}

fn bytes_per_frame(v: &[u32], delta: bool) -> f64 {
    let raw: Vec<u8> = v
        .iter()
        .scan(0u32, |prev, &x| {
            let d = x.wrapping_sub(*prev);
            *prev = x;
            Some(if delta { d } else { x })
        })
        .flat_map(u32::to_le_bytes)
        .collect();
    zstd::encode_all(&raw[..], 3).expect("zstd").len() as f64 / v.len() as f64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("watch") => watch(&args[1], args[2].parse().expect("seconds")),
        Some("size") => {
            let mut all = Vec::new();
            for f in &args[1..] {
                let v = frametimes(f);
                let us: Vec<u32> = v.iter().map(|x| x / 1000).collect();
                println!(
                    "{:6} frames ns plain {:.2} delta {:.2} | us plain {:.2} delta {:.2} B/frame  {f}",
                    v.len(),
                    bytes_per_frame(&v, false),
                    bytes_per_frame(&v, true),
                    bytes_per_frame(&us, false),
                    bytes_per_frame(&us, true)
                );
                all.extend(v);
            }
            for block in all.chunks(BLOCK) {
                let p = bytes_per_frame(block, false);
                println!(
                    "concatenated {} frames: {p:.2} B/frame, {:.2} MB per hour at 144 FPS",
                    block.len(),
                    p * 144.0 * 3600.0 / 1e6
                );
            }
        }
        _ => eprintln!("watch DB SECONDS | size CSV..."),
    }
}
