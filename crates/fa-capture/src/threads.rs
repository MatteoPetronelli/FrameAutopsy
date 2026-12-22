//! Thread to process map from the classic thread events (start, end, rundown): context switches carry thread ids only.

use crate::record::ColdRecord;
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct ThreadMap {
    pids: HashMap<u32, u32>,
}

impl ThreadMap {
    pub fn apply(&mut self, record: &ColdRecord) {
        let ColdRecord::Thread {
            pid, tid, alive, ..
        } = *record
        else {
            return;
        };
        if alive {
            // A reused thread id takes its new process.
            self.pids.insert(tid, pid);
        } else {
            self.pids.remove(&tid);
        }
    }

    pub fn pid_of(&self, tid: u32) -> Option<u32> {
        self.pids.get(&tid).copied()
    }

    pub fn len(&self) -> usize {
        self.pids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pids.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{decode, Decoded};
    use crate::view::{guids, EventView};

    fn event(opcode: u8, pid: u32, tid: u32) -> Option<ColdRecord> {
        let mut data = vec![0u8; 8];
        data[..4].copy_from_slice(&pid.to_le_bytes());
        data[4..].copy_from_slice(&tid.to_le_bytes());
        let v = EventView {
            provider: guids::THREAD,
            id: 0,
            version: 3,
            opcode,
            timestamp: 0,
            pid: 0,
            tid: 0,
            cpu: 0,
            ptr32: false,
            data: &data,
        };
        match decode(&v) {
            Decoded::Cold(r) => Some(r),
            _ => None,
        }
    }

    #[test]
    fn start_rundown_end_and_reuse() {
        let mut m = ThreadMap::default();
        m.apply(&event(3, 10, 100).unwrap()); // rundown
        m.apply(&event(1, 10, 101).unwrap()); // start
        assert_eq!((m.pid_of(100), m.pid_of(101)), (Some(10), Some(10)));
        m.apply(&event(2, 10, 100).unwrap()); // end
        assert_eq!(m.pid_of(100), None);
        m.apply(&event(1, 20, 101).unwrap()); // reused id, its end event lost
        assert_eq!(m.pid_of(101), Some(20));
        assert_eq!(event(4, 20, 101), None, "the end rundown changes nothing");
    }
}
