//! WIN-04 / SYNC-02 layout: header validation and one round trip per slot.

use fa_sync::layout::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Atomics: pointers made from a shared reference may write (interior mutability), and the test pokes the header.
fn mem() -> Vec<AtomicU64> {
    (0..total_bytes() / 8).map(|_| AtomicU64::new(0)).collect()
}

fn base(m: &[AtomicU64]) -> *mut u8 {
    m.as_ptr() as *mut u8
}

fn open(m: &[AtomicU64], bytes: usize) -> Result<ShmReader, LayoutError> {
    // SAFETY: `m` is 8-aligned and lives past the reader in each test.
    unsafe { ShmReader::open(base(m), bytes) }
}

fn set_header(m: &[AtomicU64], word: usize, v: u64) {
    m[word].store(v, Ordering::Relaxed);
}

#[test]
fn a_fresh_region_round_trips_every_slot() {
    let m = mem();
    // SAFETY: zero-filled, 8-aligned, large enough, single writer.
    let mut w = unsafe { ShmWriter::init(base(&m), total_bytes()) }.unwrap();
    let r = open(&m, total_bytes()).unwrap();
    let mut s = [7u64; STATUS_WORDS];
    s[0] = 42;
    w.write_status(&s);
    let mut p = [0u64; PROBE_WORDS];
    p[31] = 9;
    w.write_probes(&p);
    let mut f = [0u64; FRAME_WORDS];
    f[513] = 5;
    w.write_frames(&f);
    let (mut so, mut po, mut fo) = ([0; STATUS_WORDS], [0; PROBE_WORDS], [0; FRAME_WORDS]);
    assert!(r.read_status(&mut so, 10).is_ok() && so == s);
    assert!(r.read_probes(&mut po, 10).is_ok() && po == p);
    assert!(r.read_frames(&mut fo, 10).is_ok() && fo == f);
}

#[test]
fn a_reader_rejects_a_wrong_magic_version_or_size() {
    let m = mem();
    assert_eq!(open(&m, total_bytes()).err(), Some(LayoutError::BadMagic)); // never initialised
                                                                            // SAFETY: as above.
    unsafe { ShmWriter::init(base(&m), total_bytes()) }.unwrap();
    assert!(open(&m, total_bytes()).is_ok());
    assert_eq!(
        open(&m, total_bytes() - 8).err(),
        Some(LayoutError::TooSmall)
    );
    set_header(&m, 1, VERSION + 1);
    assert_eq!(open(&m, total_bytes()).err(), Some(LayoutError::BadVersion));
    set_header(&m, 1, VERSION);
    set_header(&m, 2, total_bytes() as u64 + 8);
    assert_eq!(open(&m, total_bytes()).err(), Some(LayoutError::BadSize));
    set_header(&m, 2, total_bytes() as u64);
    set_header(&m, 0, MAGIC ^ 1);
    assert_eq!(open(&m, total_bytes()).err(), Some(LayoutError::BadMagic));
}
