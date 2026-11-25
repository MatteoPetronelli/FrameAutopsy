//! What `fa install` leaves in `%ProgramData%\FrameAutopsy\config` (admin-only write): the installing user's SID, which
//! becomes the third ACE of the shared memory and the pipe (threat T06). Without a valid SID the collector refuses to
//! start rather than fall back to a broader ACL.

use fa_core::untrusted::read_file;
use std::path::Path;

pub const CONFIG_FILE: &str = "config";

/// `S-1-<digits>(-<digits>)+`, nothing else: the value is spliced into an SDDL string.
pub fn valid_sid(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("S-1-") else {
        return false;
    };
    s.len() <= 100
        && rest.contains('-')
        && rest
            .split('-')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn parse(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("sid="))
        .map(str::trim)
        .filter(|s| valid_sid(s))
        .map(str::to_owned)
}

pub fn read_sid(data_dir: &Path) -> Result<String, String> {
    let bytes = read_file(&data_dir.join(CONFIG_FILE), 1024).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "config is not UTF-8".to_string())?;
    parse(&text).ok_or_else(|| "config has no valid sid= line".to_string())
}

/// SYSTEM and Administrators full control, the installing user read-only (shared memory).
pub fn shm_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;{sid})")
}

/// SYSTEM and Administrators full control, the installing user read and write (command pipe).
pub fn pipe_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{sid})")
}

/// Mutex: SYSTEM and Administrators only.
pub const MUTEX_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_well_formed_sids_are_accepted() {
        assert!(valid_sid("S-1-5-21-1004336348-1177238915-682003330-1000"));
        for bad in [
            "",
            "S-1-",
            "S-1-5",
            "S-1-5-)(A;;GA;;;WD",
            "S-1-5--1",
            "s-1-5-21-1",
            "S-1-5-21-1 ",
            "S-2-5-21-1",
        ] {
            assert!(!valid_sid(bad), "{bad:?}");
        }
        assert_eq!(
            parse("junk\nsid=S-1-5-21-1-2\n").as_deref(),
            Some("S-1-5-21-1-2")
        );
        assert_eq!(parse("sid=S-1-5-21-1)(A;;GA;;;WD"), None);
        assert!(pipe_sddl("S-1-5-21-1-2").ends_with("(A;;GRGW;;;S-1-5-21-1-2)"));
    }
}
