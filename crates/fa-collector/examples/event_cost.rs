//! Throwaway spike of `capture-loss`: cost per event of each step, and fixed cost of the 2 s check of the collector loop.
use fa_capture::capture::Capture;
use fa_capture::decode::decode;
use fa_capture::record::{ColdRecord, HotRecord};
use fa_capture::synthetic::Synthetic;
use fa_collector::analysis::Analysis;
use fa_core::matrix::Matrix;
use fa_core::probe_plan::CpuUsage;
use fa_core::window::{Event, Tracker};
use fa_probe::plan::running_games;
use fa_sync::spsc::ring;
use fa_win::{procs, selfstat, windows};
use std::collections::HashMap;
use std::hint::black_box;
use std::time::Instant;

const N: u64 = 4_000_000;
const HZ: u64 = 2_688_000_000;
const THREADS: u32 = 4096;

fn per_event(name: &str, f: impl FnOnce()) {
    let t = Instant::now();
    f();
    println!(
        "{name:<34} {:>7.1} ns",
        t.elapsed().as_nanos() as f64 / N as f64
    );
}

/// About 60 000 switches a second over 12 CPUs, thread ids spread as in a real system.
fn switch(i: u64) -> HotRecord {
    HotRecord::CSwitch {
        ts: i * (HZ / 60_000),
        new_tid: (i.wrapping_mul(0x9E37_79B9) >> 7) as u32 % THREADS * 4,
        old_tid: 0,
        cpu: (i % 12) as u16,
        new_priority: 8,
        old_priority: 8,
    }
}

fn analysis(games: bool) -> Analysis {
    let mut a = Analysis::new(HZ, 0);
    for t in 0..THREADS {
        a.cold(&ColdRecord::Thread {
            ts: 0,
            pid: t / 16,
            tid: t * 4,
            alive: true,
        });
    }
    if games {
        a.set_games(&[(7, "lab".into())], 0);
    }
    a
}

fn cpu_ms(n: u32, mut f: impl FnMut()) -> f64 {
    let a = selfstat::own_usage().unwrap().cpu_100ns;
    for _ in 0..n {
        f();
    }
    (selfstat::own_usage().unwrap().cpu_100ns - a) as f64 / 1e4 / f64::from(n)
}

fn main() {
    let _ = fa_win::thread::pin_current_thread(2);
    let s = Synthetic::new();
    per_event("decode", || {
        for i in 0..N {
            black_box(decode(&s.event(i)));
        }
    });
    let (hp, mut hc) = ring(1 << 16);
    let (cp, mut cc) = ring(1 << 16);
    let mut c = Capture::new(hp, cp);
    per_event("decode + push + pop", || {
        for i in 0..N {
            c.on_event(&s.event(i));
            if i % 1024 == 0 {
                while let Some(r) = hc.pop() {
                    black_box(r);
                }
                while cc.pop().is_some() {}
            }
        }
    });
    let mut a = analysis(true);
    per_event("analysis, one game", || {
        for i in 0..N {
            a.hot(black_box(&switch(i)));
        }
    });
    let mut a = analysis(false);
    per_event("analysis, no game", || {
        for i in 0..N {
            a.hot(black_box(&switch(i)));
        }
    });
    let mut u = CpuUsage::new(0);
    per_event("  of which lookup + CPU usage", || {
        for i in 0..N {
            if let HotRecord::CSwitch {
                ts, new_tid, cpu, ..
            } = black_box(switch(i))
            {
                let g = a.threads.pid_of(new_tid) == Some(7);
                u.switch(cpu, ts, new_tid, g);
            }
        }
    });
    let mut t = Tracker::new(HZ);
    per_event("  of which window", || {
        for i in 0..N {
            t.event(black_box(i * (HZ / 60_000)), Event::Switch);
        }
    });
    let m = Matrix::embedded().unwrap();
    println!("CPU per call (ms), called every 2 s:");
    println!(
        "  process list     {:.2}",
        cpu_ms(60, || {
            black_box(procs::process_list().unwrap());
        })
    );
    println!(
        "  visible windows  {:.2}  (called twice)",
        cpu_ms(60, || {
            black_box(windows::visible_windows());
        })
    );
    println!(
        "  matrix parse     {:.2}",
        cpu_ms(200, || {
            black_box(Matrix::embedded().unwrap());
        })
    );
    let list = procs::process_list().unwrap();
    let names: HashMap<u32, String> = list.into_iter().collect();
    let wins = windows::visible_windows();
    println!(
        "  match, {} processes, {} windows  {:.2}",
        names.len(),
        wins.len(),
        cpu_ms(100, || {
            for (pid, name) in &names {
                let own: Vec<(String, String)> = wins
                    .iter()
                    .filter(|w| w.pid == *pid)
                    .map(|w| (name.clone(), w.class.clone()))
                    .collect();
                black_box(running_games(&m, std::slice::from_ref(name), &own));
            }
        })
    );
}
