//! Layout of the collector's shared mapping (WIN-04 / SYNC-02): a 4-word header, then three seqlock slots.
//!
//! Header words: magic, version, total size in bytes, slot count. The writer fills words 1 to 3 first and stores the
//! magic last with `Release`; a reader loads the magic with `Acquire` first, so a reader never trusts a half-written
//! header. The collector never reads the region back (design D-4): it only writes.

use crate::seqlock::{region_bytes, word, SeqReader, SeqWriter, Stale};
use std::sync::atomic::Ordering;

pub const MAGIC: u64 = 0x4641_5348_4D45_4D31; // "FASHMEM1"
/// Raise it with any change of the slots: a reader of another version must refuse the mapping.
pub const VERSION: u64 = 2;
pub const STATUS_WORDS: usize = 24;
pub const PROBE_WORDS: usize = 32;
/// Frametime slot: word 0 = frames published so far, words 1.. = ring of the latest frametimes (ns).
pub const FRAME_WORDS: usize = 514;
const HEADER_BYTES: usize = 32;
const SLOTS: [usize; 3] = [STATUS_WORDS, PROBE_WORDS, FRAME_WORDS];

/// Size in bytes of the whole mapping.
pub const fn total_bytes() -> usize {
    HEADER_BYTES
        + region_bytes(STATUS_WORDS)
        + region_bytes(PROBE_WORDS)
        + region_bytes(FRAME_WORDS)
}

const fn slot_offset(slot: usize) -> usize {
    let mut off = HEADER_BYTES;
    let mut i = 0;
    while i < slot {
        off += region_bytes(SLOTS[i]);
        i += 1;
    }
    off
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    TooSmall,
    BadMagic,
    BadVersion,
    BadSize,
}

pub struct ShmWriter {
    status: SeqWriter,
    probes: SeqWriter,
    frames: SeqWriter,
}

impl ShmWriter {
    /// Writes the header and prepares the three slots.
    ///
    /// # Safety
    /// `base` points to `bytes` valid, 8-aligned, zero-filled bytes (a fresh mapping) that outlive the writer; there is
    /// no other writer.
    pub unsafe fn init(base: *mut u8, bytes: usize) -> Result<Self, LayoutError> {
        if bytes < total_bytes() {
            return Err(LayoutError::TooSmall);
        }
        let header = base.cast::<u64>();
        for (i, v) in [0, VERSION, total_bytes() as u64, SLOTS.len() as u64]
            .iter()
            .enumerate()
            .skip(1)
        {
            // SAFETY: the header words 1 to 3 lie inside the region (`bytes >= total_bytes()`).
            let w = unsafe { word(header, i) };
            w.store(*v, Ordering::Relaxed);
        }
        // SAFETY: word 0 lies inside the region.
        let magic = unsafe { word(header, 0) };
        magic.store(MAGIC, Ordering::Release);
        let status = Self::slot(base, 0, STATUS_WORDS);
        let probes = Self::slot(base, 1, PROBE_WORDS);
        let frames = Self::slot(base, 2, FRAME_WORDS);
        Ok(Self {
            status,
            probes,
            frames,
        })
    }

    /// # Safety (of the caller, `init`)
    /// The slot lies inside the region and there is no other writer.
    fn slot(base: *mut u8, i: usize, words: usize) -> SeqWriter {
        // SAFETY: `init` checked `bytes >= total_bytes()`, and the slot offsets add up to it.
        let ptr = unsafe { base.add(slot_offset(i)) };
        // SAFETY: the slot is 8-aligned (header and slots are multiples of 8 bytes) and has one writer (`init` contract).
        unsafe { SeqWriter::new(ptr, words) }
    }

    pub fn write_status(&mut self, p: &[u64; STATUS_WORDS]) {
        self.status.write(p);
    }
    pub fn write_probes(&mut self, p: &[u64; PROBE_WORDS]) {
        self.probes.write(p);
    }
    pub fn write_frames(&mut self, p: &[u64; FRAME_WORDS]) {
        self.frames.write(p);
    }
}

pub struct ShmReader {
    status: SeqReader,
    probes: SeqReader,
    frames: SeqReader,
}

impl ShmReader {
    /// Validates the header, then prepares the three slots.
    ///
    /// # Safety
    /// `base` points to `bytes` valid, 8-aligned bytes (possibly mapped read-only) that outlive the reader.
    pub unsafe fn open(base: *const u8, bytes: usize) -> Result<Self, LayoutError> {
        if bytes < total_bytes() {
            return Err(LayoutError::TooSmall);
        }
        let header = base.cast_mut().cast::<u64>();
        // SAFETY: the header words lie inside the region (`bytes >= total_bytes()`).
        let magic = unsafe { word(header, 0) }.load(Ordering::Acquire);
        // SAFETY: as above.
        let version = unsafe { word(header, 1) }.load(Ordering::Relaxed);
        // SAFETY: as above.
        let size = unsafe { word(header, 2) }.load(Ordering::Relaxed);
        if magic != MAGIC {
            return Err(LayoutError::BadMagic);
        }
        if version != VERSION {
            return Err(LayoutError::BadVersion);
        }
        if size != total_bytes() as u64 {
            return Err(LayoutError::BadSize);
        }
        let status = Self::slot(base, 0, STATUS_WORDS);
        let probes = Self::slot(base, 1, PROBE_WORDS);
        let frames = Self::slot(base, 2, FRAME_WORDS);
        Ok(Self {
            status,
            probes,
            frames,
        })
    }

    fn slot(base: *const u8, i: usize, words: usize) -> SeqReader {
        // SAFETY: `open` checked `bytes >= total_bytes()`, and the slot offsets add up to it.
        let ptr = unsafe { base.add(slot_offset(i)) };
        // SAFETY: the slot is 8-aligned and lies inside the validated region.
        unsafe { SeqReader::new(ptr, words) }
    }

    pub fn read_status(&self, out: &mut [u64; STATUS_WORDS], retries: u32) -> Result<u64, Stale> {
        self.status.read(out, retries)
    }
    pub fn read_probes(&self, out: &mut [u64; PROBE_WORDS], retries: u32) -> Result<u64, Stale> {
        self.probes.read(out, retries)
    }
    pub fn read_frames(&self, out: &mut [u64; FRAME_WORDS], retries: u32) -> Result<u64, Stale> {
        self.frames.read(out, retries)
    }
}
