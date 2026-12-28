//! Windows named-pipe plumbing shared by `keepasszero-proxy` and the client's pipe server
//! (D24). The only module of this crate with `unsafe`; every call is a plain Win32 call.
//!
//! - The pipe's name comes from the current user's SID, so another user's pipe is never used.
//! - [`Pipe`] does overlapped I/O, so one thread can read while another writes on the same
//!   handle (a synchronous pipe handle would serialise them and deadlock the relay).
//! - Nothing here logs; errors are the OS error kinds only.

#![allow(unsafe_code)]

use std::io::{self, Read, Write};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, DisconnectNamedPipe, GetNamedPipeServerProcessId};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

/// Prefix of every pipe name.
pub const PIPE_PREFIX: &str = r"\\.\pipe\keepasszero-browser-";

fn last_error() -> io::Error {
    // SAFETY: plain call.
    io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
}

/// UTF-16, NUL terminated.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Read a NUL-terminated UTF-16 string.
///
/// # Safety
/// `p` must point to a NUL-terminated UTF-16 string.
pub unsafe fn string_from_wide(p: *const u16) -> String {
    let mut len = 0;
    // SAFETY: the caller promises a terminator.
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` elements were just read.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

/// The text form of a SID (`S-1-5-21-...`).
///
/// # Safety
/// `sid` must point to a valid SID.
pub unsafe fn sid_to_string(sid: *mut core::ffi::c_void) -> io::Result<String> {
    let mut text: *mut u16 = null_mut();
    // SAFETY: valid SID, valid out pointer.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(last_error());
    }
    // SAFETY: the call returned a NUL-terminated string that we free once.
    let s = unsafe { string_from_wide(text) };
    unsafe { LocalFree(text.cast()) };
    Ok(s)
}

/// The text form of the SID of the user this process runs as.
pub fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: plain calls; the token is closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(last_error());
    }
    let result = user_sid_of(token);
    // SAFETY: opened above.
    unsafe { CloseHandle(token) };
    result
}

/// The text form of the user SID of an open process token (`TOKEN_QUERY`).
fn user_sid_of(token: HANDLE) -> io::Result<String> {
    let mut len = 0u32;
    // SAFETY: a size query; failure with a length is expected.
    unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len) };
    if len == 0 {
        return Err(last_error());
    }
    // u64 elements: TOKEN_USER holds pointers and needs 8-byte alignment.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `buf` has at least `len` bytes.
    if unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) } == 0 {
        return Err(last_error());
    }
    // SAFETY: the buffer holds a TOKEN_USER whose SID points inside the buffer.
    unsafe { sid_to_string((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// Two SIDs are the same user; a SID that could not be read matches nothing.
fn same_user(me: io::Result<String>, server: io::Result<String>) -> bool {
    matches!((me, server), (Ok(me), Ok(server)) if me == server)
}

/// The user SID (text) of the process with this id, when it can be read.
fn user_sid_of_process(pid: u32) -> io::Result<String> {
    // SAFETY: plain calls; both handles are closed below.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(last_error());
        }
        let mut token: HANDLE = null_mut();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        let error = last_error();
        CloseHandle(process);
        if opened == 0 {
            return Err(error);
        }
        let result = user_sid_of(token);
        CloseHandle(token);
        result
    }
}

/// The pipe name for a SID text: a short hash, never the SID itself.
pub fn pipe_name_for_sid(sid: &str) -> String {
    let digest = Sha256::digest(sid.as_bytes());
    let mut name = String::from(PIPE_PREFIX);
    for b in digest.iter().take(8) {
        name.push_str(&format!("{b:02x}"));
    }
    name
}

/// The pipe the current user's KeePassZero listens on.
pub fn pipe_name() -> io::Result<String> {
    Ok(pipe_name_for_sid(&current_user_sid()?))
}

/// A manual-reset event.
pub struct Event(HANDLE);

// SAFETY: an event handle may be used from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    pub fn new() -> io::Result<Event> {
        // SAFETY: no security attributes, no name.
        let h = unsafe { CreateEventW(null(), 1, 0, null()) };
        if h.is_null() {
            Err(last_error())
        } else {
            Ok(Event(h))
        }
    }

    pub fn set(&self) {
        // SAFETY: valid handle.
        unsafe { SetEvent(self.0) };
    }

    /// Wait up to `limit` for the event: `true` when it was set.
    pub fn wait(&self, limit: Duration) -> bool {
        let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: valid handle.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: owned handle.
        unsafe { CloseHandle(self.0) };
    }
}

struct Inner {
    handle: HANDLE,
    closed: AtomicBool,
}

// SAFETY: overlapped I/O on one handle is safe from several threads.
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: owned handle, closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// One end of a named pipe, cloneable across threads (clones share the handle).
#[derive(Clone)]
pub struct Pipe(Arc<Inner>);

fn map_error(code: u32) -> io::Error {
    match code {
        ERROR_OPERATION_ABORTED => io::Error::from(io::ErrorKind::ConnectionAborted),
        ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED => {
            io::Error::from(io::ErrorKind::BrokenPipe)
        }
        c => io::Error::from_raw_os_error(c as i32),
    }
}

impl Pipe {
    /// Open the pipe `name` as a client. Identification level only: the server cannot
    /// impersonate this process. A busy pipe is retried for about five seconds: the server
    /// makes its next instance as soon as it has taken a client, but it needs a processor for
    /// that, and half a second was too short on a busy machine.
    pub fn connect(name: &str) -> io::Result<Pipe> {
        let wname = wide(name);
        for _ in 0..100 {
            // SAFETY: valid NUL-terminated name.
            let h = unsafe {
                CreateFileW(
                    wname.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE {
                // SAFETY: a fresh overlapped pipe handle.
                return Ok(unsafe { Pipe::from_raw(h) });
            }
            // SAFETY: plain call.
            if unsafe { GetLastError() } != ERROR_PIPE_BUSY {
                return Err(last_error());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::from(io::ErrorKind::TimedOut))
    }

    /// Client side: whether the process that owns the server end of this pipe runs as the
    /// current user. The pipe name is public, so another user (or a program that took the name
    /// first) could stand in for KeePassZero; the proxy must not hand it the browser's
    /// messages. Anything that cannot be checked is "no".
    pub fn server_is_current_user(&self) -> bool {
        let mut pid = 0u32;
        // SAFETY: valid pipe handle and out pointer.
        if unsafe { GetNamedPipeServerProcessId(self.0.handle, &mut pid) } == 0 || pid == 0 {
            return false;
        }
        same_user(current_user_sid(), user_sid_of_process(pid))
    }

    /// Take ownership of an overlapped pipe handle.
    ///
    /// # Safety
    /// `handle` must be a valid pipe handle opened with `FILE_FLAG_OVERLAPPED`, owned by
    /// the caller, who gives it up.
    pub unsafe fn from_raw(handle: HANDLE) -> Pipe {
        Pipe(Arc::new(Inner {
            handle,
            closed: AtomicBool::new(false),
        }))
    }

    pub fn as_raw(&self) -> HANDLE {
        self.0.handle
    }

    /// Starts an operation and waits for it, until `end` when there is one.
    fn overlapped(
        &self,
        end: Option<Instant>,
        start: impl FnOnce(*mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        if self.0.closed.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::ConnectionAborted));
        }
        let event = Event::new()?;
        // SAFETY: OVERLAPPED is plain data; all zero is its initial state.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = event.0;
        if start(&mut ov) == 0 {
            // SAFETY: plain call.
            let code = unsafe { GetLastError() };
            if code != ERROR_IO_PENDING {
                return Err(map_error(code));
            }
        }
        let late = end.is_some_and(|end| !event.wait(end.saturating_duration_since(Instant::now())));
        // A shutdown that raced with the start would miss this operation: cancel again.
        if late || self.0.closed.load(Ordering::SeqCst) {
            // SAFETY: valid handle and overlapped structure.
            unsafe { CancelIoEx(self.0.handle, &ov) };
        }
        let mut n = 0u32;
        // SAFETY: waits until this operation completes; `ov` outlives it.
        if unsafe { GetOverlappedResult(self.0.handle, &ov, &mut n, 1) } == 0 {
            // SAFETY: plain call.
            return Err(map_error(unsafe { GetLastError() }));
        }
        Ok(n as usize)
    }

    /// Wait for a client on a server instance. `Ok(false)`: `stop` was set first. A client
    /// that connected and left at once, or a failed wait, is an `Err`: the instance can be
    /// [`disconnect`](Pipe::disconnect)ed and listened on again.
    pub fn wait_connect(&self, stop: &Event) -> io::Result<bool> {
        let event = Event::new()?;
        // SAFETY: as above.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = event.0;
        // SAFETY: valid handle and overlapped structure.
        if unsafe { ConnectNamedPipe(self.0.handle, &mut ov) } != 0 {
            return Ok(true);
        }
        // SAFETY: plain call.
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED => return Ok(true),
            ERROR_IO_PENDING => {}
            code => return Err(map_error(code)),
        }
        let handles = [event.0, stop.0];
        // SAFETY: two valid handles.
        let r = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        let connected = r == WAIT_OBJECT_0;
        let stopped = r == WAIT_OBJECT_0 + 1;
        // A failed wait is an error, never a stop: the caller must not mistake it for one.
        let wait_error = (!connected && !stopped).then(last_error);
        if !connected {
            // SAFETY: valid handle and overlapped structure.
            unsafe { CancelIoEx(self.0.handle, &ov) };
        }
        let mut n = 0u32;
        // SAFETY: waits for the (possibly cancelled) operation, so `ov` is not in use after.
        let ok = unsafe { GetOverlappedResult(self.0.handle, &ov, &mut n, 1) };
        if connected {
            if ok == 0 {
                // SAFETY: plain call.
                return match unsafe { GetLastError() } {
                    ERROR_PIPE_CONNECTED => Ok(true),
                    code => Err(map_error(code)),
                };
            }
            Ok(true)
        } else if let Some(error) = wait_error {
            Err(error)
        } else {
            Ok(false)
        }
    }

    /// Fail every pending and later operation on this pipe (all clones).
    pub fn shutdown(&self) {
        self.0.closed.store(true, Ordering::SeqCst);
        // SAFETY: a null overlapped cancels all of this process's pending operations.
        unsafe { CancelIoEx(self.0.handle, null()) };
    }

    /// Server side: end the connection so the client sees end of file.
    pub fn disconnect(&self) {
        // SAFETY: valid server handle.
        unsafe { DisconnectNamedPipe(self.0.handle) };
    }

    pub fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let ptr = buf.as_mut_ptr();
        let h = self.0.handle;
        match self.overlapped(None, |ov| {
            // SAFETY: `buf` stays borrowed until the operation completes.
            unsafe { ReadFile(h, ptr.cast(), len, null_mut(), ov) }
        }) {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            other => other,
        }
    }

    pub fn write_some(&self, buf: &[u8]) -> io::Result<usize> {
        self.write_until(None, buf)
    }

    /// Writes that fail once `limit` is over. A frame may be cut off then, so the connection has
    /// to end.
    pub fn writer(&self, limit: Duration) -> TimedWriter<'_> {
        TimedWriter {
            pipe: self,
            end: Instant::now() + limit,
        }
    }

    fn write_until(&self, end: Option<Instant>, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let ptr = buf.as_ptr();
        let h = self.0.handle;
        self.overlapped(end, |ov| {
            // SAFETY: as in `read_some`.
            unsafe { WriteFile(h, ptr.cast(), len, null_mut(), ov) }
        })
    }
}

/// See [`Pipe::writer`].
pub struct TimedWriter<'a> {
    pipe: &'a Pipe,
    end: Instant,
}

impl Write for TimedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pipe.write_until(Some(self.end), buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_some(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_some(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn name_is_short_and_hides_the_sid() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"));
        let name = pipe_name_for_sid(&sid);
        assert!(name.starts_with(PIPE_PREFIX));
        assert_eq!(name.len(), PIPE_PREFIX.len() + 16);
        assert!(!name.contains(&sid));
        assert_eq!(name, pipe_name().unwrap());
        assert_ne!(name, pipe_name_for_sid("S-1-5-21-1-2-3-1001"));
    }

    #[test]
    fn only_equal_readable_sids_are_the_same_user() {
        let ok = |s: &str| Ok(s.to_owned());
        assert!(same_user(ok("S-1-5-21-1"), ok("S-1-5-21-1")));
        assert!(!same_user(ok("S-1-5-21-1"), ok("S-1-5-21-2")));
        assert!(!same_user(
            ok("S-1-5-21-1"),
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        ));
        assert!(!same_user(
            Err(io::Error::from(io::ErrorKind::NotFound)),
            ok("S-1-5-21-1")
        ));
    }

    #[test]
    fn this_process_is_its_own_user() {
        assert!(same_user(
            current_user_sid(),
            user_sid_of_process(std::process::id())
        ));
    }

    #[test]
    fn missing_pipe_is_not_found() {
        let e = Pipe::connect(r"\\.\pipe\keepasszero-browser-does-not-exist")
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }
}
