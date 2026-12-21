use fa_core::window::{
    closed_buffer, Event, FrameRec, Pool, ProbeSample, Spike, Tracker, Trigger, POOL_SLOTS,
};
use fa_sync::counting::{assert_no_alloc, CountingAlloc};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

/// 1 tick = 1 us.
const HZ: u64 = 1_000_000;

fn f(ts: u64, frametime: u64) -> FrameRec {
    FrameRec { ts, frametime }
}

/// Two seconds of steady frames; returns the trigger and the next timestamp.
fn steady(frametime: u64) -> (Trigger, u64) {
    let mut t = Trigger::new(HZ);
    let mut ts = 0;
    while ts < 2 * HZ {
        ts += frametime;
        assert_eq!(t.push(f(ts, frametime)), None);
    }
    (t, ts)
}

#[test]
fn spike_at_144_fps_fires_once_and_a_second_one_joins() {
    let (mut t, ts) = steady(6_900);
    assert_eq!(t.push(f(ts + 20_000, 20_000)), Some(Spike::New));
    assert_eq!(t.push(f(ts + 520_000, 20_000)), Some(Spike::Joined));
    assert_eq!(t.push(f(ts + 1_600_000, 20_000)), None, "window emptied");
}

#[test]
fn a_spike_more_than_a_second_later_is_a_new_incident() {
    let (mut t, mut ts) = steady(6_900);
    ts += 20_000;
    assert_eq!(t.push(f(ts, 20_000)), Some(Spike::New));
    let end = ts + 1_100_000;
    while ts < end {
        ts += 6_900;
        t.push(f(ts, 6_900));
    }
    assert_eq!(t.push(f(ts + 20_000, 20_000)), Some(Spike::New));
}

#[test]
fn the_double_median_term_holds_at_144_and_30_fps() {
    for (base, under, over) in [(6_900, 13_700, 14_000), (33_300, 66_000, 67_000)] {
        let (mut t, ts) = steady(base);
        assert_eq!(t.push(f(ts + under, under)), None, "{base}");
        assert_eq!(
            t.push(f(ts + under + over, over)),
            Some(Spike::New),
            "{base}"
        );
    }
}

#[test]
fn the_4_ms_term_holds_above_250_fps() {
    // Median 2 ms: 5 ms is over twice the median but not over median + 4 ms.
    let (mut t, ts) = steady(2_000);
    assert_eq!(t.push(f(ts + 5_000, 5_000)), None);
    assert_eq!(t.push(f(ts + 11_100, 6_100)), Some(Spike::New));
}

/// Runs a tracker at 100 FPS up to `until`, with one event and one probe per frame.
fn run(tr: &mut Tracker, pool: &mut Pool, ts: &mut u64, until: u64) -> usize {
    let mut closed = closed_buffer();
    let mut n = 0;
    while *ts < until {
        *ts += 10_000;
        tr.event(*ts, Event::Switch);
        tr.probe(ProbeSample {
            ts: *ts,
            cpu: 1,
            khz: 4_000_000,
        });
        tr.frame(f(*ts, 10_000), pool, &mut closed);
        n += closed.len();
        for s in closed.drain(..) {
            pool.recycle(s);
        }
    }
    n
}

#[test]
fn a_snapshot_spans_10_s_before_and_2_s_after_even_after_the_ring_wrapped() {
    let (mut tr, mut pool, mut ts) = (Tracker::new(HZ), Pool::default(), 0);
    run(&mut tr, &mut pool, &mut ts, 120 * HZ);
    let mut closed = closed_buffer();
    let t = ts + 50_000;
    assert_eq!(
        tr.frame(f(t, 50_000), &mut pool, &mut closed),
        Some(Spike::New)
    );
    ts = t;
    while closed.is_empty() {
        ts += 10_000;
        tr.event(ts, Event::Switch);
        tr.frame(f(ts, 10_000), &mut pool, &mut closed);
    }
    let s = &closed[0];
    assert_eq!((s.trigger_ts, s.spikes), (t, 1));
    let (first, last) = (s.frames[0].ts, s.frames.last().unwrap().ts);
    assert!(t - first <= 10 * HZ && t - first > 10 * HZ - 20_000);
    assert!(last - t <= 2 * HZ && last - t > 2 * HZ - 20_000);
    assert!(
        s.frames.windows(2).all(|w| w[0].ts < w[1].ts),
        "no duplicate"
    );
    assert!(s.buckets.windows(2).all(|w| w[0].index < w[1].index));
    let span = (s.buckets.last().unwrap().index - s.buckets[0].index) * HZ / 100;
    assert!(span > 11 * HZ + HZ / 2 && span <= 12 * HZ, "{span}");
    assert!(!s.probes.is_empty());
}

#[test]
fn an_exhausted_pool_drops_and_counts() {
    let (mut tr, mut pool, mut ts) = (Tracker::new(HZ), Pool::default(), 0);
    let mut kept = closed_buffer();
    for _ in 0..POOL_SLOTS + 2 {
        let until = ts + 3 * HZ;
        while ts < until {
            ts += 10_000;
            tr.frame(f(ts, 10_000), &mut pool, &mut kept);
        }
        ts += 50_000;
        tr.frame(f(ts, 50_000), &mut pool, &mut kept);
    }
    assert_eq!(pool.dropped, 2);
}

fn run_quiet(
    tr: &mut Tracker,
    pool: &mut Pool,
    ts: &mut u64,
    closed: &mut fa_core::window::Closed,
    until: u64,
) {
    while *ts < until {
        *ts += 10_000;
        tr.event(*ts, Event::Switch);
        tr.frame(f(*ts, 10_000), pool, closed);
    }
}

#[test]
fn push_trigger_copy_and_close_allocate_nothing() {
    let (mut tr, mut pool, mut ts) = (Tracker::new(HZ), Pool::default(), 0);
    run(&mut tr, &mut pool, &mut ts, 2 * HZ);
    let mut buf = closed_buffer();
    assert_no_alloc(|| {
        run_quiet(&mut tr, &mut pool, &mut ts, &mut buf, 20 * HZ);
        ts += 50_000;
        assert_eq!(
            tr.frame(f(ts, 50_000), &mut pool, &mut buf),
            Some(Spike::New)
        );
        assert!(buf.is_empty());
    });
    let mut closed = closed_buffer();
    assert_no_alloc(|| tr.close_before(ts + 3 * HZ, &mut closed));
    assert_eq!(closed.len(), 1);
}
