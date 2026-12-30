//! Throwaway spike of `capture-loss`: how many stored incidents coincide with a hole in the kernel events?
//! A full ring drops every class, and a system with a game running never has 10 ms without a context switch.
use fa_storage::Store;
use std::collections::BTreeMap;

fn main() {
    let path = std::path::Path::new("C:/ProgramData/FrameAutopsy/store.db");
    let s = Store::open_read_only(path).expect("store");
    let games: BTreeMap<u64, String> = s
        .summaries()
        .expect("summaries")
        .into_iter()
        .map(|r| (r.session, r.game))
        .collect();
    // Per game: incidents, spikes over a hole (under 5 %, under 20 % of the median), slices, holes among slices.
    let mut by: BTreeMap<String, [u64; 5]> = BTreeMap::new();
    let mut sizes: BTreeMap<u64, [u64; 2]> = BTreeMap::new();
    let mut unreadable = 0;
    for e in s.incidents().expect("incidents") {
        let Ok(i) = s.load(e.id) else {
            unreadable += 1;
            continue;
        };
        let width = (i.tick_hz / 100).max(1);
        let count: BTreeMap<u64, u32> = i.buckets.iter().map(|b| (b.index, b.cswitch)).collect();
        let (Some(first), Some(last)) = (count.keys().next(), count.keys().last()) else {
            continue;
        };
        let mut v: Vec<u32> = (*first..=*last)
            .map(|k| count.get(&k).copied().unwrap_or(0))
            .collect();
        let slices = v.clone();
        v.sort_unstable();
        let median = f64::from(v[v.len() / 2]);
        let Some(f) = i.frames.iter().find(|f| f.ts == i.trigger_ts) else {
            continue;
        };
        // The slices that overlap the long frame by at least half.
        let from = (f.ts - f.frametime + width / 2) / width;
        let to = (f.ts + width / 2) / width;
        let low = (from..to.max(from + 1))
            .map(|k| f64::from(count.get(&k).copied().unwrap_or(0)))
            .fold(f64::MAX, f64::min);
        let game = games.get(&e.session).cloned().unwrap_or_default();
        let hole = low < 0.05 * median;
        let r = by.entry(game).or_default();
        r[0] += 1;
        r[1] += u64::from(hole);
        r[2] += u64::from(low < 0.2 * median);
        r[3] += slices.len() as u64;
        r[4] += slices
            .iter()
            .filter(|c| f64::from(**c) < 0.05 * median)
            .count() as u64;
        let ms = f.frametime * 1000 / i.tick_hz;
        let bin = [20, 30, 50, 100, 300, u64::MAX]
            .into_iter()
            .find(|b| ms < *b)
            .unwrap_or(0);
        let z = sizes.entry(bin).or_default();
        z[0] += 1;
        z[1] += u64::from(hole);
        if hole {
            let mut k = from;
            while f64::from(count.get(&k).copied().unwrap_or(0)) < 0.05 * median && k < to {
                k += 1;
            }
        }
    }
    println!(
        "unreadable {unreadable}\ngame: incidents, hole<5%, low<20%, slices, slices that are holes"
    );
    for (g, r) in by {
        println!(
            "{g}: {r:?}  suspect {:.1} %  background {:.3} %",
            100.0 * r[1] as f64 / r[0] as f64,
            100.0 * r[4] as f64 / r[3] as f64
        );
    }
    println!("by spike size (under N ms): [incidents, over a hole] {sizes:?}");
}
