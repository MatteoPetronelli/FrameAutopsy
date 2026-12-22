//! Words of the status slot (16 `u64`) and of the frame slot. The collector writes, `fa collector status` and the UI
//! read. Frame slot: word 0 = frames published so far, words 1..=513 = ring of `(pid << 32) | frametime_ns` (frametime
//! saturated at `u32::MAX`).

pub const SHM_NAME: &str = r"Global\FrameAutopsy.Shm";

pub const HEARTBEAT_MS: usize = 0; // Unix time in ms of the last publication
pub const PID: usize = 1;
pub const UPTIME_S: usize = 2;
pub const FRAMES: usize = 3;
pub const HOT_DROPPED: usize = 4;
pub const COLD_DROPPED: usize = 5;
pub const EVENTS: usize = 6;
pub const TSC: usize = 7; // 1 = TSC timebase, 0 = QPC fallback
pub const CPU_PERMILLE: usize = 8; // own CPU, 1/1000 of one logical CPU, averaged since start
pub const PRIVATE_KIB: usize = 9; // own private working set
pub const CMD_OK: usize = 10;
pub const CMD_REJECTED: usize = 11;
pub const OBSERVING: usize = 12; // 1 while the ETW session runs
pub const PRIVATE_PEAK_KIB: usize = 14; // peak private working set since start
pub const BASELINE_OK: usize = 13; // 1 when the health baseline was read and valid

/// Incidents stored (high 32 bits) and dropped (low 32 bits) since start.
pub const INCIDENTS: usize = 15;

/// A reader that sees no heartbeat for this long treats the collector as gone.
pub const STALE_MS: u64 = 5_000;

pub fn describe(w: &[u64; 16], now_ms: u64) -> String {
    let age = now_ms.saturating_sub(w[HEARTBEAT_MS]);
    format!(
        "pid {} up {} s, heartbeat {} ms ago{}\nframes {} | events {} | dropped hot {} cold {} | timebase {} | observing {} | baseline {}\n\
         incidents stored {} dropped {}\n\
         own CPU {:.1} % of one logical CPU (30 min), private {} MiB (peak {} MiB) | commands ok {} rejected {}",
        w[PID], w[UPTIME_S], age, if age > STALE_MS { " (STALE)" } else { "" },
        w[FRAMES], w[EVENTS], w[HOT_DROPPED], w[COLD_DROPPED],
        if w[TSC] == 1 { "TSC" } else { "QPC" },
        if w[OBSERVING] == 1 { "yes" } else { "no" },
        if w[BASELINE_OK] == 1 { "ok" } else { "none" },
        w[INCIDENTS] >> 32, w[INCIDENTS] & 0xffff_ffff,
        w[CPU_PERMILLE] as f64 / 10.0, w[PRIVATE_KIB] / 1024, w[PRIVATE_PEAK_KIB] / 1024, w[CMD_OK], w[CMD_REJECTED],
    )
}
