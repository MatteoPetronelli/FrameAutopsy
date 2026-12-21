//! Lot 8 spike, task 2.2 (SIMD-01): stored bytes of 12 s of real frame timestamps under three encodings.
//! `cargo run --release -p fa-storage --example codec_spike -- FRAMES.csv...` (`fa capture --frames-csv` files).
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::time::Instant;

const LEVEL: i32 = 3;
type Encoder = fn(&[u64]) -> Vec<u8>;

fn zstd_msgpack(v: &[u64]) -> Vec<u8> {
    zstd::encode_all(&rmp_serde::to_vec(v).unwrap()[..], LEVEL).unwrap()
}

fn deltas(ts: &[u64]) -> Vec<u64> {
    ts.iter()
        .scan(0, |prev, &t| Some(t - std::mem::replace(prev, t)))
        .collect()
}

/// Delta-of-delta, zigzag, LEB128.
fn dod_varint(ts: &[u64]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev = 0i64;
    for d in deltas(ts) {
        let dd = d as i64 - prev;
        prev = d as i64;
        let mut z = ((dd << 1) ^ (dd >> 63)) as u64;
        while z >= 0x80 {
            out.push(z as u8 | 0x80);
            z >>= 7;
        }
        out.push(z as u8);
    }
    out
}

fn main() {
    let encoders: [(&str, Encoder); 3] = [
        ("zstd", zstd_msgpack),
        ("delta+zstd", |t| zstd_msgpack(&deltas(t))),
        ("dod+zigzag+varint+zstd", |t| {
            zstd::encode_all(&dod_varint(t)[..], LEVEL).unwrap()
        }),
    ];
    let mut windows: Vec<(String, Vec<u64>)> = Vec::new();
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).unwrap();
        let hz: u64 = text
            .split_once("tick_hz=")
            .and_then(|(_, r)| r.split_whitespace().next()?.parse().ok())
            .expect("tick_hz header");
        let mut chains: HashMap<(&str, &str), Vec<u64>> = HashMap::new();
        for line in text
            .lines()
            .filter(|l| l.starts_with(|c: char| c.is_ascii_digit()))
        {
            let f: Vec<&str> = line.split(',').collect();
            chains
                .entry((f[0], f[1]))
                .or_default()
                .push(f[3].parse().unwrap());
        }
        let mut ts = chains
            .into_values()
            .max_by_key(Vec::len)
            .unwrap_or_default();
        ts.sort_unstable();
        // One window per file: the 12 s with the most frames, the worst case for size.
        let (mut best, mut j) = (0..0, 0);
        for i in 0..ts.len() {
            while j < ts.len() && ts[j] - ts[i] <= 12 * hz {
                j += 1;
            }
            if j - i > best.len() && ts[ts.len() - 1] - ts[i] >= 12 * hz {
                best = i..j;
            }
        }
        if !best.is_empty() {
            let name = path.rsplit(['/', '\\']).next().unwrap().to_string();
            // Test data for the codec's round trip: ticks only, no pid or address.
            let text: String = ts[best.clone()].iter().map(|t| format!("{t}\n")).collect();
            std::fs::create_dir_all("lab/fixtures/snapshots").unwrap();
            std::fs::write(
                format!("lab/fixtures/snapshots/{}", name.replace(".csv", ".ts")),
                text,
            )
            .unwrap();
            windows.push((name, ts[best].to_vec()));
        }
    }
    println!("{} windows of 12 s, zstd level {LEVEL}", windows.len());
    for (name, w) in &windows {
        let sizes: Vec<usize> = encoders.iter().map(|(_, e)| e(w).len()).collect();
        println!("{name}: {} frames, bytes {sizes:?}", w.len());
    }
    let mut base = 0;
    for (name, encode) in [encoders[1], encoders[0], encoders[2]] {
        let total: usize = windows.iter().map(|(_, w)| encode(w).len()).sum();
        let t = Instant::now();
        for _ in 0..200 {
            for (_, w) in &windows {
                std::hint::black_box(encode(std::hint::black_box(w)));
            }
        }
        let us = t.elapsed().as_secs_f64() * 1e6 / (200 * windows.len()) as f64;
        if base == 0 {
            base = total;
        }
        println!(
            "{name}: {total} bytes ({:+.1} % vs delta+zstd), {us:.0} us/window",
            (total as f64 / base as f64 - 1.0) * 100.0
        );
    }
}
