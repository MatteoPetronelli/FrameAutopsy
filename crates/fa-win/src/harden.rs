//! WIN-04: process hardening of the elevated collector. `SetDefaultDllDirectories` (threat T02: no DLL from a writable
//! directory) and the single-instance mutex (design D-3). Neither touches any other process.

use crate::sec::SecurityDescriptor;
use std::io;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// From now on this process loads DLLs from System32 only (call it first thing in `main`).
pub fn restrict_dll_search() -> io::Result<()> {
    // SAFETY: plain call with a documented flag; it only changes this process's DLL search policy.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A named mutex held for the life of the process; a second holder of the same name gets `None`.
pub struct SingleInstance(HANDLE);

// SAFETY: a mutex handle may be used and closed from any thread; this type never waits on it.
unsafe impl Send for SingleInstance {}

impl SingleInstance {
    /// `Ok(None)` when another instance already holds `name`. The mutex is created with the descriptor `sddl`.
    pub fn acquire(name: &str, sddl: &str) -> io::Result<Option<Self>> {
        let sd = SecurityDescriptor::from_sddl(sddl)?;
        let attrs = sd.attributes();
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: `attrs` points to a descriptor that outlives the call; `wide` is NUL-terminated; not initially owned.
        let h = unsafe { CreateMutexW(&attrs, 0, wide.as_ptr()) };
        let err = io::Error::last_os_error();
        if h.is_null() {
            return Err(err);
        }
        if err.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            // SAFETY: `h` is a valid handle to the other instance's mutex, closed once.
            unsafe { CloseHandle(h) };
            return Ok(None);
        }
        Ok(Some(Self(h)))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_holder_of_the_same_name_gets_none_until_the_first_drops() {
        let name = format!("Local\\FaTestMutex{}", std::process::id());
        let sddl = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;WD)";
        let first = SingleInstance::acquire(&name, sddl).unwrap();
        assert!(first.is_some());
        assert!(SingleInstance::acquire(&name, sddl).unwrap().is_none());
        drop(first);
        assert!(SingleInstance::acquire(&name, sddl).unwrap().is_some());
    }

    #[test]
    fn restricting_the_dll_search_path_succeeds() {
        restrict_dll_search().unwrap();
    }
}
