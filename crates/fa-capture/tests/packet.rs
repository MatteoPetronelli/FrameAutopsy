//! ETW delivers a real-time session in packets (its buffers are flushed once a second), larger than a ring and faster than
//! a consumer that wakes every 20 ms.

use fa_capture::capture::Capture;
use fa_capture::record::HotRecord;
use fa_capture::synthetic::Synthetic;
use fa_sync::spsc::ring;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn ts(r: &HotRecord) -> u64 {
    match *r {
        HotRecord::Present { ts, .. }
        | HotRecord::DxgPresent { ts, .. }
        | HotRecord::Dpc { ts, .. }
        | HotRecord::CSwitch { ts, .. }
        | HotRecord::DiskIo { ts, .. } => ts,
        HotRecord::FramesLost => panic!("a present event was dropped"),
    }
}

#[test]
fn a_packet_larger_than_the_ring_loses_nothing_and_keeps_its_order() {
    const EVENTS: u64 = 40_000;
    let (hp, mut hc) = ring(4096);
    let (cp, mut cc) = ring(4096);
    let done = Arc::new(AtomicBool::new(false));
    let consumer = std::thread::spawn({
        let done = Arc::clone(&done);
        move || {
            let (mut hot, mut cold) = (Vec::new(), 0u64);
            loop {
                let last = done.load(Ordering::Acquire);
                while cc.pop().is_some() {
                    cold += 1;
                }
                while let Some(r) = hc.pop() {
                    hot.push(ts(&r));
                }
                if last {
                    return (hot, cold);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    });
    let stream = Synthetic::new();
    let mut capture = Capture::new(hp, cp);
    for i in 0..EVENTS {
        capture.on_event(&stream.event(i));
    }
    done.store(true, Ordering::Release);
    let (hot, cold) = consumer.join().unwrap();
    let s = capture.stats();
    assert_eq!(
        (s.hot_dropped, s.cold_dropped, s.frames_dropped),
        (0, 0, 0),
        "{s:?}"
    );
    assert_eq!((hot.len() as u64, cold), (s.hot, s.cold));
    assert!(hot.windows(2).all(|w| w[0] < w[1]), "order kept");
}
