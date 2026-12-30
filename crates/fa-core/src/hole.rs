//! Is a stored long frame doubtful? A running system switches threads in every 10 ms slice: a slice almost without
//! context switches means that events were lost there, and a lost present event makes a false long frame. A real freeze of
//! the whole system leaves the same trace, so the answer is "uncertain", never "false".

use crate::window::{Bucket, FrameRec};

/// A slice is a hole below `1 / HOLE` of the median context switches of the incident: 5 % (calibrate).
const HOLE: u64 = 20;
/// Slices of one incident: 12 s. More is a corrupt record.
const MAX_SLICES: u64 = 1300;

/// `true` when a slice at least half covered by a long frame is a hole. The long frames are the one that opened the
/// incident and the longest one, which the views show. `buckets` is sorted by index; a missing one had no event.
pub fn uncertain(tick_hz: u64, trigger_ts: u64, frames: &[FrameRec], buckets: &[Bucket]) -> bool {
    let width = (tick_hz / 100).max(1);
    let (Some(first), Some(last)) = (buckets.first(), buckets.last()) else {
        return false;
    };
    let (first, last) = (first.index, last.index);
    if last < first || last - first >= MAX_SLICES {
        return false;
    }
    let count = |index: u64| {
        buckets
            .binary_search_by_key(&index, |b| b.index)
            .map_or(0, |k| u64::from(buckets[k].cswitch))
    };
    let mut all: Vec<u64> = (first..=last).map(count).collect();
    all.sort_unstable();
    let median = all[all.len() / 2];
    let trigger = frames.iter().find(|f| f.ts == trigger_ts);
    let longest = frames.iter().max_by_key(|f| f.frametime);
    trigger.into_iter().chain(longest).any(|f| {
        let slice = |ts: u64| ts.saturating_add(width / 2) / width;
        let covered = slice(f.ts.saturating_sub(f.frametime))..slice(f.ts);
        (covered.start.max(first)..covered.end.min(last + 1)).any(|k| count(k) * HOLE < median)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 tick = 1 us, a slice = 10 000 ticks.
    const HZ: u64 = 1_000_000;
    const START: u64 = 100_000_000;

    /// 12 s of frames at 100 FPS, 100 switches per slice. The presents in `lost` are missing, and so are the switches of
    /// `empty` slices (relative to the start).
    fn incident(
        lost: std::ops::Range<u64>,
        empty: std::ops::Range<u64>,
        left: u32,
    ) -> (Vec<FrameRec>, Vec<Bucket>) {
        let mut prev = START;
        let mut frames = Vec::new();
        for i in (1..1200).filter(|i| !lost.contains(i)) {
            let ts = START + i * 10_000;
            frames.push(FrameRec {
                ts,
                frametime: ts - prev,
            });
            prev = ts;
        }
        let buckets = (0..1200)
            .map(|i| Bucket {
                index: START / 10_000 + i,
                cswitch: if empty.contains(&i) { left } else { 100 },
                ..Bucket::default()
            })
            .filter(|b| b.cswitch > 0)
            .collect();
        (frames, buckets)
    }

    fn check(f: &[FrameRec], b: &[Bucket]) -> bool {
        let t = f.iter().max_by_key(|f| f.frametime).unwrap().ts;
        uncertain(HZ, t, f, b)
    }

    #[test]
    fn a_false_stutter_made_by_lost_events_is_uncertain_and_a_real_one_is_not() {
        // Every event of 80 ms is lost: the next frame looks 90 ms long.
        let (f, b) = incident(1000..1008, 1000..1008, 0);
        assert_eq!(f.iter().map(|f| f.frametime).max(), Some(90_000));
        assert!(check(&f, &b));
        // The game really stalls for 90 ms while the system goes on.
        let (f, b) = incident(1000..1008, 0..0, 0);
        assert!(!check(&f, &b));
    }

    #[test]
    fn a_hole_elsewhere_does_not_count() {
        let (f, b) = incident(1000..1008, 500..508, 0);
        assert!(!check(&f, &b));
        // Right before and right after the long frame, which covers slices 999 to 1007.
        let (f, b) = incident(1000..1008, 990..999, 0);
        assert!(!check(&f, &b));
        let (f, b) = incident(1000..1008, 1008..1015, 0);
        assert!(!check(&f, &b));
    }

    #[test]
    fn a_slice_counts_when_at_least_half_of_it_is_covered() {
        // Frames shifted by 6 ms: the long one covers 40 % of slice 999 and 60 % of slice 1008.
        let shifted = |empty| {
            let (mut f, b) = incident(1000..1008, empty, 0);
            f.iter_mut().for_each(|f| f.ts += 6_000);
            check(&f, &b)
        };
        assert!(!shifted(999..1000));
        assert!(shifted(1008..1009));
    }

    #[test]
    fn the_threshold_is_five_percent_of_the_median() {
        let (f, b) = incident(1000..1008, 1003..1004, 4);
        assert!(check(&f, &b));
        let (f, b) = incident(1000..1008, 1003..1004, 5);
        assert!(!check(&f, &b));
    }

    #[test]
    fn the_longest_frame_counts_even_when_another_one_opened_the_incident() {
        let (f, b) = incident(1000..1008, 1000..1008, 0);
        assert!(uncertain(HZ, f[900].ts, &f, &b));
    }

    #[test]
    fn a_corrupt_or_empty_record_is_not_flagged_and_does_not_panic() {
        let (f, mut b) = incident(1000..1008, 1000..1008, 0);
        assert!(!uncertain(HZ, 0, &f, &[]));
        assert!(!uncertain(HZ, 0, &[], &b));
        b.last_mut().unwrap().index = u64::MAX;
        assert!(!uncertain(0, u64::MAX, &f, &b));
        b.reverse();
        assert!(!uncertain(HZ, 0, &f, &b));
    }
}
