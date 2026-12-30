//! Throwaway spike of `capture-loss`: length and spacing of the holes in the kernel events, per game.
use fa_storage::Store;
use std::collections::BTreeMap;

#[derive(Default)]
struct Shape {
    incidents: u64,
    with_hole: u64,
    medians: Vec<u32>,
    lengths: Vec<u64>,
    gaps: Vec<u64>,
    // Holes that contain a normal frame end (frames survived) and holes without any.
    frames_inside: [u64; 2],
}

fn deciles(v: &mut [u64]) -> Vec<u64> {
    v.sort_unstable();
    if v.is_empty() {
        return Vec::new();
    }
    (0..=10).map(|d| v[(v.len() - 1) * d / 10]).collect()
}

fn main() {
    let path = std::path::Path::new("C:/ProgramData/FrameAutopsy/store.db");
    let s = Store::open_read_only(path).expect("store");
    let games: BTreeMap<u64, String> = s
        .summaries()
        .expect("summaries")
        .into_iter()
        .map(|r| (r.session, r.game))
        .collect();
    let mut by: BTreeMap<String, Shape> = BTreeMap::new();
    for e in s.incidents().expect("incidents") {
        let Ok(i) = s.load(e.id) else { continue };
        let width = (i.tick_hz / 100).max(1);
        let count: BTreeMap<u64, u32> = i.buckets.iter().map(|b| (b.index, b.cswitch)).collect();
        let (Some(&first), Some(&last)) = (count.keys().next(), count.keys().last()) else {
            continue;
        };
        let slices: Vec<u32> = (first..=last)
            .map(|k| count.get(&k).copied().unwrap_or(0))
            .collect();
        let mut v = slices.clone();
        v.sort_unstable();
        let median = v[v.len() / 2];
        let r = by
            .entry(games.get(&e.session).cloned().unwrap_or_default())
            .or_default();
        r.incidents += 1;
        r.medians.push(median);
        let hole = |c: u32| f64::from(c) < 0.05 * f64::from(median);
        let (mut prev, mut k, mut any) = (None, 0, false);
        while k < slices.len() {
            if !hole(slices[k]) {
                k += 1;
                continue;
            }
            let start = k;
            while k < slices.len() && hole(slices[k]) {
                k += 1;
            }
            any = true;
            r.lengths.push((k - start) as u64 * 10);
            if let Some(p) = prev {
                r.gaps.push((start - p) as u64 * 10);
            }
            prev = Some(start);
            let (a, b) = ((first + start as u64) * width, (first + k as u64) * width);
            let inside = i.frames.iter().any(|f| f.ts >= a && f.ts < b);
            r.frames_inside[usize::from(!inside)] += 1;
        }
        r.with_hole += u64::from(any);
    }
    for (g, mut r) in by {
        r.medians.sort_unstable();
        println!(
            "{g}: incidents {} with a hole {} holes {}",
            r.incidents,
            r.with_hole,
            r.lengths.len()
        );
        println!(
            "  median switches per 10 ms: {}",
            r.medians[r.medians.len() / 2]
        );
        println!("  length ms, deciles : {:?}", deciles(&mut r.lengths));
        println!("  start to start ms  : {:?}", deciles(&mut r.gaps));
        println!(
            "  holes with / without a frame inside: {:?}",
            r.frames_inside
        );
    }
}
