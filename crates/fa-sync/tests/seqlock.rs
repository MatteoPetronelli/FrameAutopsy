//! SYNC-02 protocol tests; they also run under Miri (`cargo +nightly miri test -p fa-sync`).

use fa_sync::seqlock::{region_bytes, SeqReader, SeqWriter, Stale};
use std::thread;

const WORDS: usize = 8;

/// Every word derives from `n`: a torn snapshot cannot be consistent.
fn payload(n: u64) -> [u64; WORDS] {
    let mut p = [0u64; WORDS];
    for (i, w) in p.iter_mut().enumerate() {
        *w = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (i as u64) ^ n;
    }
    p
}

fn region() -> Vec<u64> {
    vec![0u64; region_bytes(WORDS) / 8]
}

#[test]
fn a_reader_sees_the_last_published_payload() {
    let mut mem = region();
    let base = mem.as_mut_ptr().cast::<u8>();
    // SAFETY: `mem` is 8-aligned, big enough, outlives both ends, one writer.
    let (mut w, r) = unsafe { (SeqWriter::new(base, WORDS), SeqReader::new(base, WORDS)) };
    let mut out = [0u64; WORDS];
    w.write(&payload(1));
    assert_eq!(r.read(&mut out, 10), Ok(2));
    assert_eq!(out, payload(1));
    w.write(&payload(2));
    assert_eq!(r.read(&mut out, 10), Ok(4));
    assert_eq!(out, payload(2));
}

#[test]
fn a_writer_that_died_mid_write_makes_the_reader_report_stale() {
    let mut mem = region();
    mem[0] = 3; // odd counter: a write began and never ended
    let base = mem.as_mut_ptr().cast::<u8>();
    // SAFETY: as above.
    let r = unsafe { SeqReader::new(base, WORDS) };
    let mut out = [0u64; WORDS];
    assert_eq!(r.read(&mut out, 1000), Err(Stale));
}

#[test]
fn two_threads_never_produce_a_torn_snapshot() {
    let n: u64 = if cfg!(miri) { 200 } else { 300_000 };
    let mut mem = region();
    let ptr = mem.as_mut_ptr().cast::<u8>();
    // SAFETY: as above; `mem` outlives the scope.
    let (mut w, r) = unsafe { (SeqWriter::new(ptr, WORDS), SeqReader::new(ptr, WORDS)) };
    thread::scope(|s| {
        s.spawn(move || {
            for i in 1..=n {
                w.write(&payload(i));
            }
        });
        s.spawn(move || {
            let mut out = [0u64; WORDS];
            let mut last = 0;
            while last < 2 * n {
                // Counter 0 means nothing was published yet: the zeroed region is not a snapshot.
                if let Ok(seq @ 1..) = r.read(&mut out, 1_000_000) {
                    assert_eq!(out, payload(seq / 2), "torn snapshot at counter {seq}");
                    assert!(seq >= last, "the counter went backwards");
                    last = seq;
                }
                if cfg!(miri) {
                    thread::yield_now();
                }
            }
        });
    });
}
