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

/// Optional lines of the config; a missing or unreadable value keeps the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `probes=on`: in-game probes. Off until the user's anti-cheat test covers them.
    pub probes: bool,
    /// `retention_days=N`.
    pub retention_days: Option<u64>,
    /// `store_cap_mb=N`.
    pub store_cap_mb: Option<u64>,
}

pub fn options(text: &str) -> Options {
    let value = |key| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(str::trim)
    };
    let number = |key| value(key).and_then(|v| v.parse().ok()).filter(|&n| n > 0);
    Options {
        probes: value("probes=") == Some("on"),
        retention_days: number("retention_days="),
        store_cap_mb: number("store_cap_mb="),
    }
}

fn text(data_dir: &Path) -> Result<String, String> {
    let bytes = read_file(&data_dir.join(CONFIG_FILE), 1024).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "config is not UTF-8".to_string())
}

pub fn read_sid(data_dir: &Path) -> Result<String, String> {
    parse(&text(data_dir)?).ok_or_else(|| "config has no valid sid= line".to_string())
}

pub fn read_options(data_dir: &Path) -> Options {
    text(data_dir).map_or_else(|_| Options::default(), |t| options(&t))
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

    #[test]
    fn probes_are_off_unless_the_config_says_on() {
        assert_eq!(options("sid=S-1-5-21-1-2\n"), Options::default());
        for off in ["probes=off", "probes=1", "# probes=on", "probes=ON"] {
            assert!(!options(off).probes, "{off}");
        }
        assert_eq!(
            options("probes=on\nretention_days=7\nstore_cap_mb=0\n"),
            Options {
                probes: true,
                retention_days: Some(7),
                store_cap_mb: None
            }
        );
    }
}
