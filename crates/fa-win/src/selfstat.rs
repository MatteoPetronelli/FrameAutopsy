//! WIN-04: the collector's own resource use, for the overhead budget (design D-9). Pseudo handle of the current
//! process only; never `OpenProcess`.

use std::io;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes,
};

#[derive(Clone, Copy, Debug)]
pub struct OwnUsage {
    /// Kernel + user CPU time of this process so far, in 100 ns units.
    pub cpu_100ns: u64,
    /// Private bytes (commit charge of private pages).
    pub private_bytes: u64,
}

fn ft(f: FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
}

pub fn own_usage() -> io::Result<OwnUsage> {
    // SAFETY: `GetCurrentProcess` takes no argument and returns the pseudo handle of this process.
    let me = unsafe { GetCurrentProcess() };
    let z = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (z, z, z, z);
    // SAFETY: `me` is the current-process pseudo handle; the four out-pointers are valid `FILETIME`s.
    if unsafe { GetProcessTimes(me, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut c = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: `me` is the pseudo handle; `PROCESS_MEMORY_COUNTERS_EX` begins with a `PROCESS_MEMORY_COUNTERS`, so the
    // pointer cast is the documented use, and `cb` holds the size of the larger struct.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            me,
            std::ptr::from_mut(&mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
            c.cb,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(OwnUsage {
        cpu_100ns: ft(kernel) + ft(user),
        private_bytes: c.PrivateUsage as u64,
    })
}

/// Kernel + user CPU time of the calling thread so far, in 100 ns units.
pub fn own_thread_cpu() -> io::Result<u64> {
    // SAFETY: `GetCurrentThread` takes no argument and returns the pseudo handle of this thread.
    let me = unsafe { GetCurrentThread() };
    let z = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (z, z, z, z);
    // SAFETY: `me` is the current-thread pseudo handle; the four out-pointers are valid `FILETIME`s.
    if unsafe { GetThreadTimes(me, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(ft(kernel) + ft(user))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_time_counts_this_thread_only() {
        let busy = || {
            let t = std::time::Instant::now();
            while t.elapsed().as_millis() < 200 {
                std::hint::spin_loop();
            }
        };
        let a = own_thread_cpu().unwrap();
        std::thread::spawn(busy).join().unwrap();
        let b = own_thread_cpu().unwrap();
        busy();
        let c = own_thread_cpu().unwrap();
        assert!(c - b > b - a, "{a} {b} {c}");
    }

    #[test]
    fn cpu_time_rises_with_work_and_private_bytes_follow_an_allocation() {
        let a = own_usage().unwrap();
        let big = vec![1u8; 64 << 20];
        let mut x = 0u64;
        for i in 0..200_000_000u64 {
            x = x.wrapping_add(i ^ big[(i as usize) & 0xFFFF] as u64);
        }
        std::hint::black_box(x);
        let b = own_usage().unwrap();
        assert!(b.cpu_100ns > a.cpu_100ns, "{a:?} {b:?}");
        assert!(
            b.private_bytes >= a.private_bytes + (32 << 20),
            "{a:?} {b:?}"
        );
        drop(big);
    }
}
