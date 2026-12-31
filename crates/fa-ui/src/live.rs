//! The live view: the collector's shared memory, read-only, through the lot 7 seqlock reader.

use fa_core::status::{HEARTBEAT_MS, SHM_NAME, STALE_MS};
use fa_sync::layout::{FRAME_WORDS, STATUS_WORDS};
use fa_sync::shared::Subscriber;
use std::collections::HashMap;

const RETRIES: u32 = 10_000;

#[derive(Debug, PartialEq)]
pub struct Live {
    pub status: [u64; STATUS_WORDS],
    /// Process id and its last frametimes in ms, oldest first; the busiest process comes first.
    pub games: Vec<(u32, Vec<f64>)>,
}

/// The last frametimes of each process, from the frame slot.
pub fn by_process(slot: &[u64; FRAME_WORDS]) -> Vec<(u32, Vec<f64>)> {
    let ring = FRAME_WORDS - 1;
    let total = slot[0] as usize;
    let mut out: Vec<(u32, Vec<f64>)> = Vec::new();
    for i in total.saturating_sub(ring)..total {
        let w = slot[1 + i % ring];
        let (pid, ms) = ((w >> 32) as u32, (w & 0xffff_ffff) as f64 / 1e6);
        match out.iter_mut().find(|(p, _)| *p == pid) {
            Some((_, v)) => v.push(ms),
            None => out.push((pid, vec![ms])),
        }
    }
    out.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    out
}

/// `None` when the heartbeat is too old: the mapping can outlive a collector that hung.
pub fn fresh(status: &[u64; STATUS_WORDS], now_ms: u64) -> bool {
    now_ms.saturating_sub(status[HEARTBEAT_MS]) <= STALE_MS
}

#[derive(Default)]
pub struct Source {
    sub: Option<Subscriber>,
    /// The collector runs, but another version of it.
    pub other_version: bool,
    names: HashMap<u32, String>,
}

impl Source {
    /// `None` when the collector is not running.
    pub fn read(&mut self, now_ms: u64) -> Option<Live> {
        if self.sub.is_none() {
            let s = Subscriber::open(SHM_NAME);
            self.other_version = s
                .as_ref()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::Unsupported);
            self.sub = s.ok();
        }
        let live = self.sub.as_ref().and_then(|s| {
            let mut status = [0; STATUS_WORDS];
            let mut slot = [0; FRAME_WORDS];
            s.reader.read_status(&mut status, RETRIES).ok()?;
            s.reader.read_frames(&mut slot, RETRIES).ok()?;
            fresh(&status, now_ms).then(|| Live {
                status,
                games: by_process(&slot),
            })
        });
        if live.is_none() {
            // An old mapping stays valid while we hold it: let it go so that a new collector is found.
            self.sub = None;
        }
        live
    }

    /// Image name of a process, from a snapshot of the process list (no handle on any process).
    pub fn name(&mut self, pid: u32) -> &str {
        if !self.names.contains_key(&pid) {
            self.names = fa_win::procs::process_list()
                .unwrap_or_default()
                .into_iter()
                .collect();
            self.names.entry(pid).or_insert("processus terminé".into());
        }
        &self.names[&pid]
    }
}
