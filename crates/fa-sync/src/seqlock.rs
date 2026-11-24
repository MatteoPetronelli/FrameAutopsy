//! Seqlock over a fixed-layout region of 64-bit words (SYNC-02), made to sit in a shared mapping (two processes).
//!
//! Layout: word 0 is the sequence counter, words `1..=words` the payload. One writer, any number of readers.
//! - Writer: counter becomes odd (a write is in progress), `Release` fence, payload stored word by word with relaxed
//!   atomic stores, counter becomes even with a `Release` store.
//! - Reader: counter loaded with `Acquire` (odd = a write is in progress, retry), payload loaded word by word with
//!   relaxed atomic loads, `Acquire` fence, counter loaded again: equal means no write overlapped, else retry.
//!
//! Payload words are accessed only through `AtomicU64` obtained from raw pointers: no `&T`/`&[u8]` into the region
//! (a reference would promise "nobody mutates this" to the compiler), no `volatile` (volatile is not synchronisation).
//! A reader retries a bounded number of times and then reports `Stale` instead of spinning (threat T10: a writer that
//! died mid-write leaves the counter odd for ever).

use std::sync::atomic::{fence, AtomicU64, Ordering};

/// The counter stayed odd or kept changing for the whole retry budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stale;

/// Size in bytes of a region holding `words` payload words.
pub const fn region_bytes(words: usize) -> usize {
    (words + 1) * 8
}

/// Word `index` of the region as an atomic.
///
/// # Safety
/// `base` points to a region valid for the returned lifetime, 8-aligned, accessed only atomically, and `index` lies
/// inside it.
pub(crate) unsafe fn word<'a>(base: *mut u64, index: usize) -> &'a AtomicU64 {
    // SAFETY: `index` lies inside the region (caller contract), so the offset stays in one allocation.
    let ptr = unsafe { base.add(index) };
    // SAFETY: `ptr` is aligned, valid for `'a` and only accessed atomically (caller contract).
    unsafe { AtomicU64::from_ptr(ptr) }
}

/// Writer end. There must be only one per region.
pub struct SeqWriter {
    base: *mut u64,
    words: usize,
}

// SAFETY: the value only holds a pointer into a region that the constructor contract makes valid from any thread;
// every access to it is atomic.
unsafe impl Send for SeqWriter {}

impl SeqWriter {
    /// # Safety
    /// `base` points to `region_bytes(words)` valid, 8-aligned bytes that outlive the writer; no other writer exists.
    pub unsafe fn new(base: *mut u8, words: usize) -> Self {
        Self {
            base: base.cast::<u64>(),
            words,
        }
    }

    /// Publishes `payload` (exactly `words` words).
    pub fn write(&mut self, payload: &[u64]) {
        assert_eq!(payload.len(), self.words, "payload size");
        // SAFETY: index 0 is inside the region (constructor contract).
        let seq = unsafe { word(self.base, 0) };
        // Only this writer stores to the counter, so a relaxed read of our own last value is exact.
        let before = seq.load(Ordering::Relaxed);
        seq.store(before.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release); // WRITE-FENCE: the odd counter is visible before any payload word
        for (i, v) in payload.iter().enumerate() {
            // SAFETY: `i + 1 <= words`, inside the region.
            let slot = unsafe { word(self.base, i + 1) };
            slot.store(*v, Ordering::Relaxed);
        }
        seq.store(before.wrapping_add(2), Ordering::Release); // WRITE-PUBLISH: payload visible before the even counter
    }
}

/// Reader end. Any number per region.
pub struct SeqReader {
    base: *mut u64,
    words: usize,
}

// SAFETY: same as `SeqWriter`: a pointer into a region made valid by the constructor contract, atomic accesses only.
unsafe impl Send for SeqReader {}

impl SeqReader {
    /// # Safety
    /// `base` points to `region_bytes(words)` valid, 8-aligned bytes that outlive the reader. The region may be mapped
    /// read-only: the reader only loads.
    pub unsafe fn new(base: *const u8, words: usize) -> Self {
        Self {
            base: base.cast_mut().cast::<u64>(),
            words,
        }
    }

    /// Copies a consistent snapshot into `out` (exactly `words` words) and returns the counter it was taken at, or
    /// `Stale` after `retries` failed attempts.
    pub fn read(&self, out: &mut [u64], retries: u32) -> Result<u64, Stale> {
        assert_eq!(out.len(), self.words, "payload size");
        // SAFETY: index 0 is inside the region (constructor contract).
        let seq = unsafe { word(self.base, 0) };
        for _ in 0..retries {
            let first = seq.load(Ordering::Acquire); // READ-ACQUIRE: pairs with WRITE-PUBLISH
            if first & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            for (i, o) in out.iter_mut().enumerate() {
                // SAFETY: `i + 1 <= words`, inside the region.
                let slot = unsafe { word(self.base, i + 1) };
                *o = slot.load(Ordering::Relaxed);
            }
            fence(Ordering::Acquire); // READ-FENCE: payload loads happen before the second counter load
            if seq.load(Ordering::Relaxed) == first {
                return Ok(first);
            }
        }
        Err(Stale)
    }
}
