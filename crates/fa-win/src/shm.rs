//! WIN-04: a named, pagefile-backed shared memory mapping with a DACL from SDDL.
//!
//! The collector creates it (read-write view, descriptor from SDDL, refuses a name that already exists: someone else
//! squatting it); the UI opens it read-only (`FILE_MAP_READ`), so a reader view cannot write. Bytes are only touched
//! through atomics by `fa-sync` (`ShmWriter` / `ShmReader`); this module hands out the base pointer and the size.

use crate::sec::SecurityDescriptor;
use std::io;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
    FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

pub struct SharedRegion {
    handle: HANDLE,
    view: *mut u8,
    bytes: usize,
}

// SAFETY: the handle and the view are valid from any thread; the bytes are only accessed atomically (`fa-sync`).
unsafe impl Send for SharedRegion {}
// SAFETY: as above; the type has no interior state besides the mapping itself.
unsafe impl Sync for SharedRegion {}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

impl SharedRegion {
    /// Creates the mapping `name` (e.g. `Global\FrameAutopsy.Shm`) of `bytes` bytes, zero-filled, with the DACL `sddl`.
    /// Fails if the name already exists.
    pub fn create(name: &str, bytes: usize, sddl: &str) -> io::Result<Self> {
        let sd = SecurityDescriptor::from_sddl(sddl)?;
        let attrs = sd.attributes();
        let name = wide(name);
        // SAFETY: `attrs` points to a descriptor that outlives the call; `name` is NUL-terminated; the pagefile
        // (`INVALID_HANDLE_VALUE`) backs the mapping; the size is split into high and low halves.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                &attrs,
                PAGE_READWRITE,
                (bytes >> 32) as u32,
                bytes as u32,
                name.as_ptr(),
            )
        };
        let err = io::Error::last_os_error();
        if handle.is_null() {
            return Err(err);
        }
        if err.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            // SAFETY: `handle` was just returned and is closed once; it refers to somebody else's mapping.
            unsafe { CloseHandle(handle) };
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "shared memory name already exists",
            ));
        }
        Self::map(handle, FILE_MAP_WRITE, bytes)
    }

    /// Opens an existing mapping read-only and maps `bytes` bytes (fails if the mapping is smaller).
    pub fn open_read(name: &str, bytes: usize) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: `name` is NUL-terminated; the access is a documented constant; the handle is not inheritable.
        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Self::map(handle, FILE_MAP_READ, bytes)
    }

    fn map(handle: HANDLE, access: u32, bytes: usize) -> io::Result<Self> {
        // SAFETY: `handle` is a valid mapping handle with at least `access`; a zero offset is page aligned.
        let view = unsafe { MapViewOfFile(handle, access, 0, 0, bytes) };
        if view.Value.is_null() {
            let err = io::Error::last_os_error();
            // SAFETY: `handle` is valid and closed once on this failure path.
            unsafe { CloseHandle(handle) };
            return Err(err);
        }
        Ok(Self {
            handle,
            view: view.Value.cast(),
            bytes,
        })
    }

    /// Base of the view (page aligned). Read-only views must only be read.
    pub fn as_ptr(&self) -> *mut u8 {
        self.view
    }

    pub fn len(&self) -> usize {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes == 0
    }

    /// The mapping's DACL as SDDL (to check what the system really holds).
    pub fn dacl(&self) -> io::Result<String> {
        crate::sec::dacl_sddl(self.handle)
    }
}

impl Drop for SharedRegion {
    fn drop(&mut self) {
        // SAFETY: the view comes from `MapViewOfFile` and is unmapped once.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view.cast(),
            })
        };
        // SAFETY: the handle is owned by this value and closed once, after the view.
        unsafe { CloseHandle(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // SY + BA full control, Everyone read: same shape as the production SDDL, with `WD` for a test that is not elevated.
    const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;WD)";

    #[test]
    fn the_dacl_read_back_has_the_expected_entries_and_a_second_create_is_refused() {
        let name = format!("Local\\FaTestShm{}", std::process::id());
        let a = SharedRegion::create(&name, 4096, SDDL).unwrap();
        let dacl = a.dacl().unwrap();
        assert!(dacl.starts_with("D:P"), "protected DACL: {dacl}");
        assert_eq!(dacl.matches("(A;").count(), 3, "three entries: {dacl}");
        assert!(dacl.contains(";;;SY)") && dacl.contains(";;;BA)") && dacl.contains(";;;WD)"));
        assert!(
            SharedRegion::create(&name, 4096, SDDL).is_err(),
            "squatting refused"
        );
    }

    #[test]
    fn a_reader_view_sees_the_writer_and_cannot_be_opened_for_write() {
        let name = format!("Local\\FaTestShmRw{}", std::process::id());
        let w = SharedRegion::create(&name, 4096, SDDL).unwrap();
        // SAFETY: the view is 4096 writable bytes and 8-aligned; this test is the only user.
        unsafe { w.as_ptr().cast::<u64>().write_volatile(0xABCD) };
        let r = SharedRegion::open_read(&name, 4096).unwrap();
        // SAFETY: the view is 4096 readable bytes and 8-aligned.
        assert_eq!(unsafe { r.as_ptr().cast::<u64>().read_volatile() }, 0xABCD);
        let wname = wide(&name);
        // SAFETY: `wname` is NUL-terminated; the call only asks the system for a handle.
        let h = unsafe { OpenFileMappingW(FILE_MAP_WRITE, 0, wname.as_ptr()) };
        assert!(h.is_null(), "write access must be denied by the DACL");
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(5),
            "access denied"
        );
    }

    #[test]
    fn a_mapping_smaller_than_the_requested_view_is_refused() {
        let name = format!("Local\\FaTestShmSmall{}", std::process::id());
        let _w = SharedRegion::create(&name, 4096, SDDL).unwrap();
        assert!(SharedRegion::open_read(&name, 1 << 20).is_err());
    }
}
