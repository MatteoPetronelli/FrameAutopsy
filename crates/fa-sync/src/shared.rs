//! Safe ends of the collector's shared mapping: `Publisher` (collector, creates it) and `Subscriber` (UI, read-only).
//! They own the mapping, so the raw pointers inside `ShmWriter` / `ShmReader` never outlive the view.

use crate::layout::{total_bytes, LayoutError, ShmReader, ShmWriter};
use fa_win::shm::SharedRegion;
use std::io;

pub struct Publisher {
    // Field order matters for drop: the writer (a raw pointer, no deref on drop) goes before the region.
    pub writer: ShmWriter,
    _region: SharedRegion,
}

impl Publisher {
    /// Creates the mapping `name` with the DACL `sddl` and writes the header. Fails if the name exists.
    pub fn create(name: &str, sddl: &str) -> io::Result<Self> {
        let region = SharedRegion::create(name, total_bytes(), sddl)?;
        // SAFETY: the view is `total_bytes()` zero-filled, page-aligned (so 8-aligned) bytes that live as long as
        // `_region`, which this struct keeps; `create` refuses an existing name, so this is the only writer.
        let writer = unsafe { ShmWriter::init(region.as_ptr(), total_bytes()) }
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        Ok(Self {
            writer,
            _region: region,
        })
    }
}

pub struct Subscriber {
    pub reader: ShmReader,
    _region: SharedRegion,
}

impl Subscriber {
    /// Opens the mapping read-only and validates its header. `ErrorKind::Unsupported`: written by another version.
    pub fn open(name: &str) -> io::Result<Self> {
        let region = SharedRegion::open_read(name, total_bytes())?;
        // SAFETY: the view is `total_bytes()` readable, page-aligned bytes that live as long as `_region`, which this
        // struct keeps; the reader only loads.
        let reader = unsafe { ShmReader::open(region.as_ptr(), total_bytes()) }.map_err(
            |e: LayoutError| {
                let kind = match e {
                    LayoutError::BadVersion | LayoutError::BadSize => io::ErrorKind::Unsupported,
                    LayoutError::BadMagic | LayoutError::TooSmall => io::ErrorKind::InvalidData,
                };
                io::Error::new(kind, format!("{e:?}"))
            },
        )?;
        Ok(Self {
            reader,
            _region: region,
        })
    }
}

#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use crate::layout::STATUS_WORDS;

    #[test]
    fn a_subscriber_reads_what_the_publisher_wrote_and_a_missing_name_fails() {
        let name = format!("Local\\FaPubSub{}", std::process::id());
        assert!(Subscriber::open(&name).is_err());
        let mut p = Publisher::create(&name, "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;WD)").unwrap();
        let s = Subscriber::open(&name).unwrap();
        let mut w = [0u64; STATUS_WORDS];
        w[3] = 99;
        p.writer.write_status(&w);
        let mut out = [0u64; STATUS_WORDS];
        s.reader.read_status(&mut out, 10).unwrap();
        assert_eq!(out, w);
    }

    #[test]
    fn a_mapping_of_the_previous_version_is_refused_as_such() {
        use std::sync::atomic::Ordering;
        let name = format!("Local\\FaOldLayout{}", std::process::id());
        // The size of version 1: a status slot of 16 words.
        let bytes = total_bytes() - 8 * (STATUS_WORDS - 16);
        let region =
            SharedRegion::create(&name, bytes, "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;WD)").unwrap();
        for (i, v) in [crate::layout::MAGIC, 1, bytes as u64].iter().enumerate() {
            // SAFETY: the first three words lie inside the fresh, page-aligned view, which outlives this use.
            let w = unsafe { crate::seqlock::word(region.as_ptr().cast(), i) };
            w.store(*v, Ordering::Release);
        }
        let e = Subscriber::open(&name).err().expect("refused");
        assert_eq!(e.kind(), io::ErrorKind::Unsupported, "{e}");
    }
}
