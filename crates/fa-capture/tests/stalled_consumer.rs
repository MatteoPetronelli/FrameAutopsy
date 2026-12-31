//! A consumer that never reads costs one bounded wait per ring, not one per event, and never blocks the shutdown.

use fa_capture::capture::{Capture, MAX_WAIT};
use fa_capture::frames::FrameExtractor;
use fa_capture::record::HotRecord;
use fa_capture::synthetic::Synthetic;
use fa_capture::view::{guids, EventView};
use fa_sync::spsc::ring;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[test]
fn a_dead_consumer_costs_one_wait_per_ring_then_drops_grow() {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let stream = Synthetic::new();
        let (hp, _hot_consumer_never_reads) = ring(256);
        let (cp, _cold_consumer_never_reads) = ring(16);
        let mut capture = Capture::new(hp, cp);
        let mut drops_at = Vec::new();
        for i in 0..400_000u64 {
            capture.on_event(&stream.event(i));
            if i % 100_000 == 99_999 {
                drops_at.push(capture.stats().hot_dropped);
            }
        }
        let _ = tx.send((drops_at, capture.stats()));
    });
    // With one wait per event the thread would never answer.
    let (drops_at, stats) = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the producer must not wait for each event");
    assert!(
        drops_at.windows(2).all(|w| w[1] > w[0]),
        "drops keep growing while the consumer is stalled: {drops_at:?}"
    );
    assert!(stats.longest_wait_us >= MAX_WAIT.as_micros() as u64);
    assert_eq!(stats.events, 400_000);
    assert_eq!(
        stats.events,
        stats.hot + stats.cold + stats.ignored + stats.unknown_version + stats.malformed
    );
}

#[test]
fn stopping_ends_a_wait_at_once() {
    let stream = Synthetic::new();
    let (hp, _hot) = ring(4);
    let (cp, _cold) = ring(4);
    let mut capture = Capture::new(hp, cp);
    let stats = capture.shared_stats();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        stats.stop_waiting();
    });
    let start = Instant::now();
    for i in 0..1000 {
        capture.on_event(&stream.event(i));
    }
    let took = start.elapsed();
    stopper.join().unwrap();
    assert!(capture.stats().longest_wait_us > 0, "it did wait");
    assert!(took < MAX_WAIT / 2, "{took:?}");
}

fn event(provider: u128, id: u16, version: u8, opcode: u8, ts: u64, data: &[u8]) -> EventView<'_> {
    EventView {
        provider,
        id,
        version,
        opcode,
        timestamp: ts,
        pid: 7,
        tid: 1,
        cpu: 0,
        ptr32: false,
        data,
    }
}

#[test]
fn no_frame_spans_a_dropped_present() {
    let (hp, mut hot) = ring(4);
    let (cp, _cold) = ring(4);
    let mut capture = Capture::new(hp, cp);
    capture.shared_stats().stop_waiting(); // a full ring drops at once
    let mut extractor = FrameExtractor::new(1_000_000);
    let mut frames = Vec::new();
    let mut drain = |marks: &mut u32| {
        while let Some(r) = hot.pop() {
            *marks += u32::from(r == HotRecord::FramesLost);
            frames.extend(extractor.push(&r).map(|f| (f.ts, f.frametime)));
        }
    };
    let present = |c: &mut Capture, ts| c.on_event(&event(guids::DXGI, 0x2a, 0, 1, ts, &[3; 24]));
    let switch = |c: &mut Capture, ts| c.on_event(&event(guids::THREAD, 0, 5, 36, ts, &[7; 28]));
    let mut marks = 0;
    present(&mut capture, 100);
    present(&mut capture, 110);
    for ts in 111..115 {
        switch(&mut capture, ts); // two fit, two are dropped
    }
    drain(&mut marks);
    present(&mut capture, 120);
    assert_eq!(marks, 0, "losing kernel activity alone breaks no chain");
    for ts in 121..125 {
        switch(&mut capture, ts); // fills the ring again
    }
    present(&mut capture, 130); // dropped
    present(&mut capture, 140); // dropped
    drain(&mut marks);
    present(&mut capture, 150);
    present(&mut capture, 160);
    drain(&mut marks);
    let s = capture.stats();
    assert_eq!((s.frames_dropped, s.hot_dropped, marks), (2, 3, 1));
    assert_eq!(frames, [(110, 10), (120, 10), (160, 10)]);
}

#[test]
fn no_frame_spans_a_loss_inside_etw() {
    for (opcode, breaks) in [(32, true), (33, true), (34, false)] {
        let (hp, mut hot) = ring(16);
        let (cp, _cold) = ring(4);
        let mut capture = Capture::new(hp, cp);
        for ts in [100, 110] {
            capture.on_event(&event(guids::DXGI, 0x2a, 0, 1, ts, &[3; 24]));
        }
        capture.on_event(&event(guids::LOST_EVENT, 0, 0, opcode, 115, &[]));
        for ts in [9_000, 9_010] {
            capture.on_event(&event(guids::DXGI, 0x2a, 0, 1, ts, &[3; 24]));
        }
        let mut extractor = FrameExtractor::new(1_000_000);
        let mut frames = Vec::new();
        while let Some(r) = hot.pop() {
            frames.extend(extractor.push(&r).map(|f| f.frametime));
        }
        let want: &[u64] = if breaks { &[10, 10] } else { &[10, 8_890, 10] };
        assert_eq!(frames, want, "opcode {opcode}");
        assert_eq!(capture.stats().loss_notices, u64::from(breaks));
        assert_eq!(capture.stats().frames_dropped, 0, "not our ring");
    }
}
