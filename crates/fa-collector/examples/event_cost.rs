//! Lot 8 spike, task 2.4: own CPU of the collector pipeline with some kernel event classes left out. Run from the
//! repository root in an ELEVATED terminal, outside any game, with a steady load: `event_cost <run-name>`.
#![forbid(unsafe_code)]

use fa_capture::capture::Capture;
use fa_capture::frames::FrameExtractor;
use fa_capture::modules::ModuleMap;
use fa_capture::processes::ProcessTable;
use fa_core::matrix::Matrix;
use fa_probe::plan::running_games;
use fa_sync::spsc::ring;
use fa_win::etw::Session;
use fa_win::{clock, procs, selfstat};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

const CSWITCH: u32 = 0x10;
const DPC_ISR: u32 = 0x20 | 0x40;
const DISK_FAULT_IMAGE: u32 = 0x100 | 0x2000 | 0x4;
const VARIANTS: [(&str, u32); 5] = [
    ("all", 0),
    ("no-cswitch", CSWITCH),
    ("no-dpc-isr", DPC_ISR),
    ("no-disk-fault-image", DISK_FAULT_IMAGE),
    (
        "presents-process-thread-only",
        CSWITCH | DPC_ISR | DISK_FAULT_IMAGE,
    ),
];
const ROUNDS: usize = 3;
const WARMUP: Duration = Duration::from_secs(3);
const MEASURE: Duration = Duration::from_secs(20);

/// (own CPU in % of one logical CPU, events/s, ring drops) over the measured window.
fn run_one(drop_flags: u32) -> std::io::Result<(f64, f64, u64)> {
    let (hot_p, mut hot) = ring(1 << 16);
    let (cold_p, mut cold) = ring(1 << 16);
    let mut capture = Capture::new(hot_p, cold_p);
    let stats = capture.shared_stats();
    let _session = Session::start_without(drop_flags, move |v| capture.on_event(v))?;
    let mut extractor = FrameExtractor::new(clock::Clock::new().hz().get());
    let (mut processes, mut modules) = (ProcessTable::default(), ModuleMap::new(true));
    let mut drain_for = |d: Duration| {
        let t = Instant::now();
        while t.elapsed() < d {
            while let Some(r) = hot.pop() {
                std::hint::black_box(extractor.push(&r));
            }
            while let Some(r) = cold.pop() {
                processes.apply(&r);
                modules.apply(&r);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        t.elapsed().as_secs_f64()
    };
    drain_for(WARMUP);
    let (before, s0) = (selfstat::own_usage()?.cpu_100ns, stats.snapshot());
    let secs = drain_for(MEASURE);
    let (after, s1) = (selfstat::own_usage()?.cpu_100ns, stats.snapshot());
    Ok((
        (after - before) as f64 / 1e7 / secs * 100.0,
        (s1.events - s0.events) as f64 / secs,
        s1.hot_dropped - s0.hot_dropped,
    ))
}

fn main() -> std::io::Result<()> {
    let run = std::env::args()
        .nth(1)
        .expect("usage: event_cost <run-name>");
    let list = procs::process_list()?;
    let images: Vec<String> = list.into_iter().map(|(_, n)| n).collect();
    let matrix = Matrix::embedded().map_err(std::io::Error::other)?;
    // Image names only: enough to refuse the native games; Minecraft is covered by the instruction to close games.
    let games = running_games(&matrix, &images, &[]);
    assert!(games.is_empty(), "close the running game first");

    let dir = std::path::Path::new("measurements/event-cost").join(run);
    std::fs::create_dir_all(&dir)?;
    let mut out = String::from("round,variant,cpu_pct,events_per_s,hot_drops\n");
    let mut cpu = [const { Vec::new() }; VARIANTS.len()];
    for round in 0..ROUNDS {
        // Rotate the order so a drifting load does not always hit the same variant.
        for k in 0..VARIANTS.len() {
            let i = (k + round) % VARIANTS.len();
            let (name, drop_flags) = VARIANTS[i];
            let (c, ev, lost) = run_one(drop_flags)?;
            println!("round {round} {name}: {c:.2} % ({ev:.0} events/s, {lost} drops)");
            writeln!(out, "{round},{name},{c:.3},{ev:.0},{lost}").unwrap();
            cpu[i].push(c);
        }
    }
    out.push_str("\nvariant,median_cpu_pct,min,max\n");
    for ((name, _), v) in VARIANTS.iter().zip(&mut cpu) {
        v.sort_by(f64::total_cmp);
        writeln!(
            out,
            "{name},{:.3},{:.3},{:.3}",
            v[ROUNDS / 2],
            v[0],
            v[ROUNDS - 1]
        )
        .unwrap();
    }
    std::fs::write(dir.join("summary.txt"), out)
}
