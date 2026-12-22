use fa_capture::frames::{Frame, FrameSource};
use fa_capture::record::{ColdRecord, HotRecord};
use fa_collector::analysis::{probes_allowed, Analysis};
use fa_core::matrix::{GameId, Matrix};
use fa_sync::counting::{assert_no_alloc, CountingAlloc};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

/// 1 tick = 1 us.
const HZ: u64 = 1_000_000;
const CPUS: [(u32, u32); 4] = [(0, 0), (1, 0), (2, 1), (3, 1)];

fn frame(ts: u64, frametime: u64) -> Frame {
    Frame {
        ts,
        pid: 7,
        swap_chain: 1,
        frametime,
        sync_interval: 0,
        source: FrameSource::Dxgi,
    }
}

fn switch(ts: u64, cpu: u16, new_tid: u32) -> HotRecord {
    HotRecord::CSwitch {
        ts,
        new_tid,
        old_tid: 0,
        cpu,
        new_priority: 8,
        old_priority: 8,
    }
}

/// Frames at 100 FPS with a game thread switching on CPU 0 and the other CPUs idle.
fn run(a: &mut Analysis, ts: &mut u64, until: u64) {
    while *ts < until {
        *ts += 10_000;
        for cpu in 0..4 {
            a.hot(&switch(*ts, cpu, if cpu == 0 { 70 } else { 0 }));
        }
        a.frame(&frame(*ts, 10_000));
    }
}

fn started() -> (Analysis, u64) {
    let mut a = Analysis::new(HZ, 0);
    a.cold(&ColdRecord::Thread {
        ts: 0,
        pid: 7,
        tid: 70,
        alive: true,
    });
    assert!(a.set_games(&[(7, "lab".into())], 1000).is_empty());
    let mut ts = 0;
    run(&mut a, &mut ts, 2 * HZ);
    (a, ts)
}

#[test]
fn records_of_a_stall_give_one_snapshot_and_a_summary() {
    let (mut a, mut ts) = started();
    assert_no_alloc(|| {
        run(&mut a, &mut ts, 12 * HZ);
        ts += 80_000;
        a.hot(&switch(ts, 0, 70));
        a.frame(&frame(ts, 80_000));
        let until = ts + 3 * HZ;
        run(&mut a, &mut ts, until);
    });
    let mut got = Vec::new();
    a.take_closed(|session, s| got.push((session, s.spikes, s.frames.len(), s.buckets.len())));
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].0, got[0].1), (1000, 1));
    assert!(got[0].2 > 1100 && got[0].3 > 1100, "{got:?}");

    // The same frames are in the recorded frametimes, handed over when the period ends or the game stops.
    assert_eq!(a.due_summaries(1000 + 10 * 60 * 1000 - 1).len(), 0);
    assert_eq!(a.take_series().count(), 0);
    let mid = a.due_summaries(1000 + 10 * 60 * 1000);
    let blocks: Vec<_> = a.take_series().collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].session_ms, 1000);
    assert_eq!(blocks[0].block.frames.len() as u64, mid[0].summary.frames);
    a.recycle_block(blocks.into_iter().next().unwrap().block);
    assert_eq!(mid[0].summary.stutters, 1);
    let until = ts + HZ;
    run(&mut a, &mut ts, until);

    let end = a.set_games(&[], 9000);
    let last: usize = a.take_series().map(|s| s.block.frames.len()).sum();
    assert_eq!(last as u64, end[0].summary.frames);
    assert_eq!(a.lost_frames(), 0);
    assert_eq!(end.len(), 1);
    assert_eq!((end[0].game.as_str(), end[0].summary.stutters), ("lab", 0));
    a.set_games(&[], 9001);
    assert!(!a.tracking());
}

#[test]
fn the_probe_mask_avoids_the_game_thread_and_needs_a_thread_map() {
    let (mut a, _) = started();
    // CPU 0 runs the game thread, CPU 1 is its sibling.
    assert_eq!(a.probe_mask(&CPUS), 0b1100);
    let mut unknown = Analysis::new(HZ, 0);
    unknown.set_games(&[(7, "lab".into())], 0);
    let mut ts = 0;
    run(&mut unknown, &mut ts, HZ);
    assert_eq!(unknown.probe_mask(&CPUS), 0);
}

#[test]
fn no_probe_without_the_opt_in_or_against_a_forbidding_game() {
    let m = Matrix::embedded().unwrap();
    assert!(!probes_allowed(false, &m, &[]));
    assert!(!probes_allowed(false, &m, &[GameId::Lol]));
    assert!(probes_allowed(true, &m, &[GameId::Lol]));
    let m = m.with_override("[lol]\nO4 = \"forbidden\"\n").unwrap();
    assert!(!probes_allowed(true, &m, &[GameId::Lol]));
}
