//! WIN-04: security descriptors from SDDL strings, and reading a kernel object's DACL back as SDDL (for tests and the
//! install check). The descriptor is the trust boundary of the shared memory and the pipe.

use std::io;
use std::ptr;
use windows_sys::Win32::Foundation::{LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};

/// A self-relative security descriptor allocated by the system, freed on drop.
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    pub fn from_sddl(sddl: &str) -> io::Result<Self> {
        let wide: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; `sd` is a valid out-pointer; the size
        // out-pointer is documented as optional (null).
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(sd))
    }

    /// Attributes for `CreateFileMappingW` / `CreateNamedPipeW`; valid while `self` lives. Not inheritable.
    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated with `LocalAlloc` by the conversion call and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

// SAFETY: the descriptor is immutable data owned by this value.
unsafe impl Send for SecurityDescriptor {}

/// The DACL of a kernel object (mapping, pipe, mutex) as an SDDL string, e.g. `D:P(A;;GA;;;SY)...`.
pub(crate) fn dacl_sddl(object: HANDLE) -> io::Result<String> {
    let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
    // SAFETY: `object` is a valid kernel object handle owned by the caller; the owner, group, DACL and SACL
    // out-pointers are optional (null) except the descriptor, which receives a `LocalAlloc` block freed below.
    let status = unsafe {
        GetSecurityInfo(
            object,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut sd,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let mut text: *mut u16 = ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: `sd` is the valid descriptor just returned; `text` and `len` are valid out-pointers.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            &mut len,
        )
    };
    let err = io::Error::last_os_error();
    // SAFETY: `sd` came from `GetSecurityInfo` (`LocalAlloc`) and is freed once.
    unsafe { LocalFree(sd) };
    if ok == 0 {
        return Err(err);
    }
    // SAFETY: on success `text` points to `len` UTF-16 units (including the final NUL) that stay valid until freed.
    let units = unsafe { std::slice::from_raw_parts(text, len as usize) };
    let s = String::from_utf16_lossy(units.strip_suffix(&[0]).unwrap_or(units));
    // SAFETY: `text` came from the conversion call (`LocalAlloc`) and is freed once, after its last use above.
    unsafe { LocalFree(text.cast()) };
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_sddl_is_refused() {
        assert!(SecurityDescriptor::from_sddl("not sddl").is_err());
        assert!(SecurityDescriptor::from_sddl("D:P(A;;GA;;;SY)").is_ok());
    }
}
