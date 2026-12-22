use fa_core::series::{Point, Recorder};
use fa_core::window::FrameRec;
use fa_sync::counting::{assert_no_alloc, CountingAlloc};

#[global_allocator]
static A: CountingAlloc = CountingAlloc;

/// 1 tick = 1 us.
const HZ: u64 = 1_000_000;

fn frame(i: u64) -> FrameRec {
    FrameRec {
        ts: 5_000 + i * 10_000,
        frametime: 10_000,
    }
}

#[test]
fn a_full_block_is_swapped_without_allocating_and_no_frame_is_missing() {
    let mut r = Recorder::with_block(HZ, 4);
    let mut out = [None, None];
    assert_no_alloc(|| {
        for i in 0..5 {
            if let Some(b) = r.push(frame(i)) {
                out[0] = Some(b);
            }
        }
        let first = out[0].take().unwrap();
        assert_eq!((first.start_ts, first.frames.len()), (5_000, 4));
        assert_eq!(
            first.frames[3],
            Point {
                at_us: 30_000,
                frametime_ns: 10_000_000
            }
        );
        r.recycle(first);
        out[1] = r.rotate();
    });
    let second = out[1].take().unwrap();
    assert_eq!((second.start_ts, second.frames.len()), (45_000, 1));
    assert_eq!(r.lost, 0);
}

#[test]
fn without_a_spare_the_new_frames_are_counted_as_lost_and_the_block_is_kept() {
    let mut r = Recorder::with_block(HZ, 2);
    let held = (0..3).find_map(|i| r.push(frame(i))).unwrap();
    assert!(r.needs_spare());
    assert!(r.rotate().is_none(), "no spare: the block keeps recording");
    assert_no_alloc(|| {
        for i in 3..7 {
            assert!(r.push(frame(i)).is_none());
        }
    });
    assert_eq!(r.lost, 3, "frame 3 filled the block, 4 to 6 are lost");
    r.recycle(held);
    let b = r.push(frame(7)).unwrap();
    assert_eq!((b.start_ts, b.frames.len()), (25_000, 2));
    r.recycle(b);
    let b = r.rotate().unwrap();
    assert_eq!(
        (b.start_ts, b.frames.len()),
        (75_000, 1),
        "the recycled block was empty"
    );
}

#[test]
fn the_end_of_a_session_gives_the_last_block_even_without_a_spare() {
    let mut r = Recorder::with_block(HZ, 2);
    let _held = (0..3).find_map(|i| r.push(frame(i))).unwrap();
    assert_eq!(r.finish().unwrap().frames.len(), 1);
    assert!(Recorder::with_block(HZ, 2).finish().is_none());
}
