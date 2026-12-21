//! Timestamp stage kept by the SIMD-01 measurement: delta-of-delta, zigzag, LEB128, before zstd.

/// Appends `v` as a zigzag LEB128 varint.
fn put(out: &mut Vec<u8>, v: i64) {
    let mut z = ((v << 1) ^ (v >> 63)) as u64;
    while z >= 0x80 {
        out.push(z as u8 | 0x80);
        z >>= 7;
    }
    out.push(z as u8);
}

pub fn encode_signed(values: impl Iterator<Item = i64>) -> Vec<u8> {
    let mut out = Vec::new();
    values.for_each(|v| put(&mut out, v));
    out
}

/// `None` on a truncated or over-long varint.
pub fn decode_signed(bytes: &[u8]) -> Option<Vec<i64>> {
    let mut out = Vec::new();
    let (mut z, mut shift) = (0u64, 0u32);
    for &b in bytes {
        if shift > 63 || (shift == 63 && b > 1) {
            return None;
        }
        z |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            out.push((z >> 1) as i64 ^ -((z & 1) as i64));
            (z, shift) = (0, 0);
        } else {
            shift += 7;
        }
    }
    (shift == 0).then_some(out)
}

pub fn encode_timestamps(ts: &[u64]) -> Vec<u8> {
    let (mut prev, mut delta) = (0u64, 0u64);
    encode_signed(ts.iter().map(|&t| {
        let d = t.wrapping_sub(prev);
        let dd = d.wrapping_sub(delta) as i64;
        (prev, delta) = (t, d);
        dd
    }))
}

pub fn decode_timestamps(bytes: &[u8]) -> Option<Vec<u64>> {
    let (mut prev, mut delta) = (0u64, 0u64);
    let dds = decode_signed(bytes)?;
    Some(
        dds.into_iter()
            .map(|dd| {
                delta = delta.wrapping_add(dd as u64);
                prev = prev.wrapping_add(delta);
                prev
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn any_timestamps_round_trip(ts in proptest::collection::vec(any::<u64>(), 0..200)) {
            prop_assert_eq!(decode_timestamps(&encode_timestamps(&ts)), Some(ts));
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = decode_timestamps(&bytes);
        }
    }

    #[test]
    fn real_frame_timestamps_round_trip() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../lab/fixtures/snapshots");
        let mut files = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            let ts: Vec<u64> = text.lines().map(|l| l.parse().unwrap()).collect();
            assert_eq!(decode_timestamps(&encode_timestamps(&ts)), Some(ts));
            files += 1;
        }
        assert!(files >= 5);
    }

    #[test]
    fn a_truncated_varint_is_refused() {
        assert_eq!(decode_signed(&[0x80]), None);
        assert_eq!(decode_signed(&[0xff; 11]), None);
    }
}
