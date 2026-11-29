//! SYNC-02 cross-process checksum test (task 2.4): this test binary starts itself as a reader process over a named
//! mapping while the parent writes in a tight loop. Every word of a payload derives from the counter, so a torn
//! snapshot is detected. `FA_XPROC_SECS` sets the duration (default 3 s; the recorded run uses 10).
//! Windows API, so not under Miri.
#![cfg(not(miri))]

use fa_sync::layout::{total_bytes, ShmReader, ShmWriter, FRAME_WORDS};
use fa_win::shm::SharedRegion;
use std::process::Command;
use std::time::{Duration, Instant};

const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;WD)";

fn secs() -> u64 {
    std::env::var("FA_XPROC_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
}

fn payload(n: u64) -> [u64; FRAME_WORDS] {
    let mut p = [0u64; FRAME_WORDS];
    for (i, w) in p.iter_mut().enumerate() {
        *w = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i as u64);
    }
    p
}

#[test]
fn reader_child() {
    let Ok(name) = std::env::var("FA_XPROC_CHILD") else {
        return; // run as an ordinary test: nothing to do
    };
    let region = SharedRegion::open_read(&name, total_bytes()).unwrap();
    // SAFETY: the view is `total_bytes()` readable, page-aligned bytes that live until the end of this function.
    let reader = unsafe { ShmReader::open(region.as_ptr(), total_bytes()) }.unwrap();
    let end = Instant::now() + Duration::from_secs(secs());
    let (mut ok, mut stale, mut torn, mut last) = (0u64, 0u64, 0u64, 0u64);
    let mut out = [0u64; FRAME_WORDS];
    while Instant::now() < end {
        match reader.read_frames(&mut out, 100_000) {
            Ok(seq) => {
                ok += 1;
                if out != payload(seq / 2) || seq < last {
                    torn += 1;
                }
                last = seq;
            }
            Err(_) => stale += 1,
        }
    }
    println!("RESULT ok={ok} stale={stale} torn={torn} last={last}");
}

#[test]
fn a_reader_process_never_sees_a_torn_snapshot() {
    if std::env::var("FA_XPROC_CHILD").is_ok() {
        return;
    }
    let name = format!("Local\\FaXproc{}", std::process::id());
    let region = SharedRegion::create(&name, total_bytes(), SDDL).unwrap();
    // SAFETY: the view is `total_bytes()` zero-filled, page-aligned bytes that outlive the writer; one writer.
    let mut writer = unsafe { ShmWriter::init(region.as_ptr(), total_bytes()) }.unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "reader_child", "--nocapture", "--test-threads=1"])
        .env("FA_XPROC_CHILD", &name)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(secs());
    let mut n = 0u64;
    while Instant::now() < end {
        n += 1;
        writer.write_frames(&payload(n));
    }
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .find_map(|l| l.find("RESULT").map(|i| &l[i..]))
        .unwrap_or_else(|| panic!("no result from the reader process: {text}"));
    println!("writer published {n} snapshots; reader: {line}");
    assert!(line.contains("torn=0"), "{line}");
    assert!(!line.contains("ok=0 "), "the reader saw nothing: {line}");
    assert!(out.status.success());
}
