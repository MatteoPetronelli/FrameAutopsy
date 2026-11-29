//! Size-bounded log under `%ProgramData%\FrameAutopsy\logs` (threat T12): one file, rotated once at the cap, so the
//! disk use is at most twice the cap. Lines carry a Unix time and a message; control characters are replaced so a
//! message cannot forge a second line. Rejections log the kind and the client pid, never received bytes.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Log {
    path: PathBuf,
    max: u64,
}

impl Log {
    pub fn new(dir: &std::path::Path, max: u64) -> Self {
        let dir = dir.join("logs");
        let _ = fs::create_dir_all(&dir);
        Self {
            path: dir.join("collector.log"),
            max,
        }
    }

    pub fn line(&mut self, msg: &str) {
        if fs::metadata(&self.path).is_ok_and(|m| m.len() > self.max) {
            let old = self.path.with_extension("log.1");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(&self.path, old);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let clean: String = msg
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(f, "{now} {clean}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_rotates_at_the_cap_and_a_message_cannot_forge_a_line() {
        let d = std::env::temp_dir().join(format!("fa-log-{}", std::process::id()));
        let mut log = Log::new(&d, 200);
        for i in 0..50 {
            log.line(&format!("entry {i}\nFORGED"));
        }
        let main = fs::read_to_string(d.join("logs/collector.log")).unwrap();
        assert!(main.lines().all(|l| l
            .split_once(' ')
            .is_some_and(|(t, _)| t.parse::<u64>().is_ok())));
        assert!(d.join("logs/collector.log.1").exists());
        assert!(fs::metadata(d.join("logs/collector.log")).unwrap().len() < 400);
    }
}
