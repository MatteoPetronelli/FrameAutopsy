//! Words of the status slot (24 `u64`) and of the frame slot. The collector writes, `fa collector status` and the UI
//! read. Frame slot: word 0 = frames published so far, words 1..=513 = ring of `(pid << 32) | frametime_ns` (frametime
//! saturated at `u32::MAX`).

pub const SHM_NAME: &str = r"Global\FrameAutopsy.Shm";

pub const HEARTBEAT_MS: usize = 0; // Unix time in ms of the last publication
pub const PID: usize = 1;
pub const UPTIME_S: usize = 2;
pub const FRAMES: usize = 3;
pub const HOT_DROPPED: usize = 4; // kernel activity records dropped by the full ring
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

pub const FRAMES_DROPPED: usize = 16; // present events dropped by the full ring
pub const ETW_EVENTS_LOST: usize = 17; // lost inside ETW, any class
pub const ETW_BUFFERS_LOST: usize = 18;
pub const LONGEST_WAIT_US: usize = 19; // longest wait of the ETW callback on a full ring
pub const ETW_CPU_PERMILLE: usize = 20; // the ETW thread's share of CPU_PERMILLE, same unit and average

/// A reader that sees no heartbeat for this long treats the collector as gone.
pub const STALE_MS: u64 = 5_000;

pub fn describe(w: &[u64; 24], now_ms: u64) -> String {
    let age = now_ms.saturating_sub(w[HEARTBEAT_MS]);
    format!(
        "pid {} up {} s, heartbeat {} ms ago{}\nframes {} | events {} | timebase {} | observing {} | baseline {}\n\
         lost: frames {}, kernel activity {}, cold {} | in ETW: events {}, buffers {} | longest wait {} ms\n\
         incidents stored {} dropped {}\n\
         own CPU {:.1} % of one logical CPU (30 min), of which ETW thread {:.1} %, private {} MiB (peak {} MiB) | commands ok {} rejected {}",
        w[PID], w[UPTIME_S], age, if age > STALE_MS { " (STALE)" } else { "" },
        w[FRAMES], w[EVENTS],
        if w[TSC] == 1 { "TSC" } else { "QPC" },
        if w[OBSERVING] == 1 { "yes" } else { "no" },
        if w[BASELINE_OK] == 1 { "ok" } else { "none" },
        w[FRAMES_DROPPED], w[HOT_DROPPED], w[COLD_DROPPED], w[ETW_EVENTS_LOST], w[ETW_BUFFERS_LOST],
        w[LONGEST_WAIT_US].div_ceil(1000),
        w[INCIDENTS] >> 32, w[INCIDENTS] & 0xffff_ffff,
        w[CPU_PERMILLE] as f64 / 10.0, w[ETW_CPU_PERMILLE] as f64 / 10.0, w[PRIVATE_KIB] / 1024, w[PRIVATE_PEAK_KIB] / 1024, w[CMD_OK], w[CMD_REJECTED],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_loss_is_shown_apart() {
        let mut w = [0; 24];
        w[FRAMES_DROPPED] = 1;
        w[HOT_DROPPED] = 2;
        w[COLD_DROPPED] = 3;
        w[ETW_EVENTS_LOST] = 4;
        w[ETW_BUFFERS_LOST] = 5;
        w[LONGEST_WAIT_US] = 6_100;
        w[CPU_PERMILLE] = 25;
        w[ETW_CPU_PERMILLE] = 18;
        let s = describe(&w, 0);
        for want in [
            "lost: frames 1, kernel activity 2, cold 3 | in ETW: events 4, buffers 5 | longest wait 7 ms",
            "own CPU 2.5 % of one logical CPU (30 min), of which ETW thread 1.8 %",
        ] {
            assert!(s.contains(want), "{s}");
        }
    }
}
