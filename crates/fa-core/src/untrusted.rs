//! Reading a file from a user-writable location (baseline, overrides) as untrusted input (threat T13): the checks run
//! on the opened handle, not on the path (no check-then-open race), links are refused, the size is capped, and errors
//! name a kind, never file content.

use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UntrustedError {
    #[error("file is larger than {0} bytes")]
    TooLarge(u64),
    #[error("file is a link or reparse point")]
    ReparsePoint,
    #[error("file cannot be read ({0:?})")]
    Io(io::ErrorKind),
}

impl From<io::Error> for UntrustedError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.kind())
    }
}

/// Opens `path` without following a reparse point, checks the handle (regular file, not a link, size), and reads at
/// most `cap` bytes.
pub fn read_file(path: &Path, cap: u64) -> Result<Vec<u8>, UntrustedError> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(UntrustedError::ReparsePoint);
        }
    }
    if !meta.is_file() {
        return Err(UntrustedError::Io(io::ErrorKind::InvalidInput));
    }
    if meta.len() > cap {
        return Err(UntrustedError::TooLarge(cap));
    }
    // `take` bounds the read even if the file grows after the check.
    let mut buf = Vec::new();
    file.take(cap + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > cap {
        return Err(UntrustedError::TooLarge(cap));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fa-untrusted-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_small_file_is_read_and_an_oversized_one_is_refused() {
        let d = dir("size");
        let p = d.join("f");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(read_file(&p, 3).unwrap(), b"abc");
        assert_eq!(read_file(&p, 2), Err(UntrustedError::TooLarge(2)));
    }

    #[test]
    fn a_missing_file_and_a_directory_are_errors_that_name_no_content() {
        let d = dir("kind");
        assert!(matches!(
            read_file(&d.join("nope"), 10),
            Err(UntrustedError::Io(io::ErrorKind::NotFound))
        ));
        assert!(read_file(&d, 10).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_link_is_refused() {
        let d = dir("link");
        let target = d.join("target");
        std::fs::write(&target, b"secret").unwrap();
        let link = d.join("link");
        let _ = std::fs::remove_file(&link);
        // Symlink creation needs a privilege or developer mode: when it is not available the test cannot say anything.
        if std::os::windows::fs::symlink_file(&target, &link).is_ok() {
            assert_eq!(read_file(&link, 100), Err(UntrustedError::ReparsePoint));
        }
    }
}
