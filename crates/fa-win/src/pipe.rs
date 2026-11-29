//! WIN-04: the collector's command pipe server. One instance (the first-instance flag makes a squatter's earlier
//! creation fail loudly), remote clients rejected, DACL from SDDL, every wait bounded by a timeout.
//!
//! Framing: a 4-byte little-endian length, then the body. The length is checked against `MAX_MESSAGE` **before** the
//! body is read; an oversized announcement is an error and the caller disconnects (the body is never read or parsed).
//! The pipe only moves bytes: what they mean is `fa-core`'s whitelist, not this module's business.

use crate::sec::SecurityDescriptor;
use std::fs::{File, OpenOptions};
use std::io;
use std::ptr;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// Largest accepted message body (design D-6).
pub use fa_core::command::MAX_MESSAGE;

#[derive(Debug)]
pub enum PipeError {
    /// The announced length exceeds `MAX_MESSAGE`; nothing of the body was read.
    TooLarge(u32),
    Timeout,
    /// The client went away.
    Closed,
    Os(io::Error),
}

pub struct PipeServer {
    pipe: HANDLE,
    event: HANDLE,
    _sd: SecurityDescriptor,
}

// SAFETY: the two handles are valid from any thread; every method takes `&self` but a server is used by one thread at
// a time (one pending overlapped operation per call, completed or cancelled before returning).
unsafe impl Send for PipeServer {}

impl PipeServer {
    /// Creates the only instance of `\\.\pipe\<name>`. Fails if the name is taken (squatting).
    pub fn create(name: &str, sddl: &str) -> io::Result<Self> {
        let sd = SecurityDescriptor::from_sddl(sddl)?;
        let attrs = sd.attributes();
        let wide: Vec<u16> = format!(r"\\.\pipe\{name}")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: `wide` is NUL-terminated; `attrs` points to a descriptor that outlives the call; one instance,
        // 64 KiB buffers, no default timeout; the flags are documented constants.
        let pipe = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX_MESSAGE as u32,
                MAX_MESSAGE as u32,
                0,
                &attrs,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: no security attributes, manual-reset, initially non-signalled, unnamed.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            let err = io::Error::last_os_error();
            // SAFETY: `pipe` is valid and closed once on this failure path.
            unsafe { CloseHandle(pipe) };
            return Err(err);
        }
        Ok(Self {
            pipe,
            event,
            _sd: sd,
        })
    }

    /// Runs one overlapped operation to completion, or cancels it when `timeout` elapses. `start` issues the call
    /// with the given `OVERLAPPED` and returns its result (non-zero = completed synchronously).
    fn run(
        &self,
        timeout: Duration,
        start: impl FnOnce(*mut OVERLAPPED) -> i32,
    ) -> Result<u32, PipeError> {
        let mut ov = OVERLAPPED {
            hEvent: self.event,
            ..Default::default()
        };
        let done = start(&mut ov);
        if done == 0 {
            let code = io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if code == ERROR_PIPE_CONNECTED {
                return Ok(0);
            }
            if code != ERROR_IO_PENDING {
                return Err(Self::map_error(code));
            }
            let ms = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
            // SAFETY: `self.event` is the valid event of this server, signalled when the pending operation ends.
            let waited = unsafe { WaitForSingleObject(self.event, ms) };
            if waited != WAIT_OBJECT_0 {
                // SAFETY: cancels the one operation pending on this handle with this `OVERLAPPED`, which is still alive.
                unsafe { CancelIoEx(self.pipe, &ov) };
                let mut n = 0u32;
                // SAFETY: waits for the cancelled operation to finish before `ov` goes out of scope.
                unsafe { GetOverlappedResult(self.pipe, &ov, &mut n, 1) };
                return Err(PipeError::Timeout);
            }
        }
        let mut n = 0u32;
        // SAFETY: the operation has completed (synchronously or by the event); `ov` and `n` are valid.
        if unsafe { GetOverlappedResult(self.pipe, &ov, &mut n, 0) } == 0 {
            let code = io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            return Err(Self::map_error(code));
        }
        Ok(n)
    }

    fn map_error(code: u32) -> PipeError {
        match code {
            ERROR_BROKEN_PIPE | ERROR_NO_DATA => PipeError::Closed,
            c => PipeError::Os(io::Error::from_raw_os_error(c as i32)),
        }
    }

    /// Waits for a client. `Ok(false)` on timeout.
    pub fn accept(&self, timeout: Duration) -> io::Result<bool> {
        let r = self.run(timeout, |ov| {
            // SAFETY: `self.pipe` is a valid overlapped server pipe; `ov` outlives the operation (see `run`).
            unsafe { ConnectNamedPipe(self.pipe, ov) }
        });
        match r {
            Ok(_) => Ok(true),
            Err(PipeError::Timeout) => Ok(false),
            Err(PipeError::Os(e)) => Err(e),
            Err(_) => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        }
    }

    fn read_exact(&self, buf: &mut [u8], deadline: Instant) -> Result<(), PipeError> {
        let mut got = 0;
        while got < buf.len() {
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = &mut buf[got..];
            let n = self.run(left, |ov| {
                // SAFETY: `chunk` is valid for writes of its length and outlives the operation (`run` completes or
                // cancels it before returning); `ov` is valid.
                unsafe {
                    ReadFile(
                        self.pipe,
                        chunk.as_mut_ptr().cast(),
                        chunk.len() as u32,
                        ptr::null_mut(),
                        ov,
                    )
                }
            })?;
            if n == 0 {
                return Err(PipeError::Closed);
            }
            got += n as usize;
        }
        Ok(())
    }

    /// Reads one framed message. The length is checked before the body is read.
    pub fn read_message(&self, timeout: Duration) -> Result<Vec<u8>, PipeError> {
        let deadline = Instant::now() + timeout;
        let mut head = [0u8; 4];
        self.read_exact(&mut head, deadline)?;
        let len = u32::from_le_bytes(head);
        if len as usize > MAX_MESSAGE {
            return Err(PipeError::TooLarge(len));
        }
        let mut body = vec![0u8; len as usize];
        self.read_exact(&mut body, deadline)?;
        Ok(body)
    }

    /// Writes one framed message (at most `MAX_MESSAGE` bytes).
    pub fn write_message(&self, body: &[u8], timeout: Duration) -> Result<(), PipeError> {
        if body.len() > MAX_MESSAGE {
            return Err(PipeError::TooLarge(body.len() as u32));
        }
        let mut frame = Vec::with_capacity(4 + body.len());
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(body);
        let deadline = Instant::now() + timeout;
        let mut sent = 0;
        while sent < frame.len() {
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = &frame[sent..];
            let n = self.run(left, |ov| {
                // SAFETY: `chunk` is valid for reads of its length and outlives the operation; `ov` is valid.
                unsafe {
                    WriteFile(
                        self.pipe,
                        chunk.as_ptr().cast(),
                        chunk.len() as u32,
                        ptr::null_mut(),
                        ov,
                    )
                }
            })?;
            sent += n as usize;
        }
        Ok(())
    }

    /// After a reply: waits (bounded) until the client closes its end, so `disconnect` cannot discard a reply the
    /// client has not read yet.
    pub fn wait_client_done(&self, timeout: Duration) {
        let mut b = [0u8; 1];
        let _ = self.read_exact(&mut b, Instant::now() + timeout);
    }

    /// Drops the current client; the server can `accept` the next one.
    pub fn disconnect(&self) {
        // SAFETY: `self.pipe` is a valid server pipe handle; no operation is pending (`run` never leaves one).
        unsafe { DisconnectNamedPipe(self.pipe) };
    }

    /// Process id of the connected client, for the rejection log only (an integer, never a handle, never acted on).
    pub fn client_pid(&self) -> io::Result<u32> {
        let mut pid = 0u32;
        // SAFETY: `self.pipe` is a valid connected server pipe; `pid` is a valid out-pointer.
        if unsafe { GetNamedPipeClientProcessId(self.pipe, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        // SAFETY: both handles are owned by this value and closed once.
        unsafe { CloseHandle(self.event) };
        // SAFETY: as above.
        unsafe { CloseHandle(self.pipe) };
    }
}

/// Client side (UI, tests): the pipe is an ordinary file for the standard library.
pub fn connect(name: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\.\pipe\{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;

    // SY + BA full control, Everyone read/write: production shape, with `WD` for a non-elevated test.
    const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;WD)";
    const T: Duration = Duration::from_secs(5);

    fn unique() -> String {
        static N: AtomicU32 = AtomicU32::new(0);
        format!(
            "FaTestPipe{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        )
    }

    /// Server thread answers `Ok(len)` or the error name for the one message it reads.
    fn exchange(body_len: usize) -> String {
        let name = unique();
        let server = PipeServer::create(&name, SDDL).unwrap();
        let t = thread::spawn(move || {
            assert!(server.accept(T).unwrap());
            match server.read_message(T) {
                Ok(b) => format!("ok {}", b.len()),
                Err(PipeError::TooLarge(n)) => {
                    server.disconnect();
                    format!("too large {n}")
                }
                Err(e) => format!("{e:?}"),
            }
        });
        let mut c = connect(&name).unwrap();
        let mut frame = (body_len as u32).to_le_bytes().to_vec();
        frame.extend(vec![7u8; body_len]);
        let _ = c.write_all(&frame); // a refused message may break the pipe before the end
        t.join().unwrap()
    }

    #[test]
    fn a_64_kib_message_is_accepted() {
        assert_eq!(exchange(64 * 1024), "ok 65536");
    }

    #[test]
    fn a_100_kib_message_is_refused_before_its_body_is_read() {
        assert_eq!(exchange(100 * 1024), "too large 102400");
    }

    #[test]
    fn a_second_server_with_the_same_name_is_refused() {
        let name = unique();
        let _a = PipeServer::create(&name, SDDL).unwrap();
        assert!(PipeServer::create(&name, SDDL).is_err());
    }

    #[test]
    fn a_silent_client_times_out_and_a_reply_round_trips() {
        let name = unique();
        let server = PipeServer::create(&name, SDDL).unwrap();
        assert!(!server.accept(Duration::from_millis(50)).unwrap());
        let _c = connect(&name).unwrap();
        assert!(server.accept(T).unwrap());
        assert!(matches!(
            server.read_message(Duration::from_millis(100)),
            Err(PipeError::Timeout)
        ));
        assert!(server.client_pid().unwrap() == std::process::id());
        server.write_message(b"hi", T).unwrap();
    }

    #[test]
    fn a_reply_written_just_before_the_disconnect_still_reaches_the_client() {
        use std::io::Read;
        let name = unique();
        let server = PipeServer::create(&name, SDDL).unwrap();
        let t = thread::spawn(move || {
            assert!(server.accept(T).unwrap());
            server.read_message(T).unwrap();
            server.write_message(b"reply", T).unwrap();
            server.wait_client_done(T);
            server.disconnect();
        });
        let mut c = connect(&name).unwrap();
        c.write_all(&[1, 0, 0, 0, 9]).unwrap();
        let mut head = [0u8; 4];
        c.read_exact(&mut head).unwrap();
        let mut body = vec![0u8; u32::from_le_bytes(head) as usize];
        c.read_exact(&mut body).unwrap();
        assert_eq!(body, b"reply");
        drop(c);
        t.join().unwrap();
    }
}
