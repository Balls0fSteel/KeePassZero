//! One plain GET with WinHTTP: the certificates, the proxy and the TLS of Windows.
//!
//! Nothing about the user is sent: no cookies, no sign-in (also not the automatic one of a company
//! network), and the same name for every version.
use super::Problem;
use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;

const AGENT: &str = "VaultBadger";

pub struct Limit {
    pub bytes: u64,
    pub time: Duration,
}

/// Hears every piece with the bytes so far and, if the server says it, the bytes in all.
type Sink<'a> = &'a mut dyn FnMut(&[u8], u64, Option<u64>) -> io::Result<()>;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Problem> {
        if raw.is_null() {
            Err(Problem::Offline)
        } else {
            Ok(Self(raw))
        }
    }
    fn set(&self, option: u32, value: u32) -> Result<(), Problem> {
        // SAFETY: a live handle and an option whose value has four bytes.
        done(unsafe { WinHttpSetOption(self.0, option, (&raw const value).cast(), 4) })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, closed once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn done(result: i32) -> Result<(), Problem> {
    if result == 0 {
        Err(Problem::Offline)
    } else {
        Ok(())
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct Address<'a> {
    host: &'a str,
    port: u16,
    path: &'a str,
    secure: bool,
}

/// An `https` address. Plain `http` only to this PC, and only in a test build.
fn split(url: &str) -> Option<Address<'_>> {
    let (rest, secure) = match url.strip_prefix("https://") {
        Some(rest) => (rest, true),
        None if cfg!(feature = "test-channel") => (url.strip_prefix("http://")?, false),
        None => return None,
    };
    let at = rest.find('/')?;
    let (place, path) = rest.split_at_checked(at)?;
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (place, if secure { 443 } else { 80 }),
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    if host.is_empty() || !host.chars().all(plain) || !(secure || host == "127.0.0.1") {
        return None;
    }
    Some(Address {
        host,
        port,
        path,
        secure,
    })
}

/// Fetch `url` into `sink`. Only a complete answer of 200 is a success.
pub fn get(url: &str, limit: Limit, sink: Sink<'_>) -> Result<(), Problem> {
    let end = Instant::now() + limit.time;
    let to = split(url).ok_or(Problem::Server)?;
    let (agent, host, path) = (wide(AGENT), wide(to.host), wide(to.path));
    // SAFETY: strings that end in a NUL; every handle is checked and closed after those made
    // from it, because locals are dropped in reverse order.
    let session = Handle::new(unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })?;
    // SAFETY: a live handle; milliseconds for the name, the connection, sending and receiving.
    done(unsafe { WinHttpSetTimeouts(session.0, 10_000, 15_000, 15_000, 30_000) })?;
    let newest = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
    // Windows 10 has no TLS 1.3 here and refuses the pair.
    session
        .set(WINHTTP_OPTION_SECURE_PROTOCOLS, newest)
        .or_else(|_| {
            session.set(
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
            )
        })?;
    // SAFETY: as above.
    let server = Handle::new(unsafe { WinHttpConnect(session.0, host.as_ptr(), to.port, 0) })?;
    let flags = if to.secure { WINHTTP_FLAG_SECURE } else { 0 };
    // SAFETY: as above; no version, referrer or accepted types are given.
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(server.0, null(), path.as_ptr(), null(), null(), null(), flags)
    })?;
    // GitHub hands a file over from another server. That one must have a certificate, too.
    request.set(
        WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    )?;
    request.set(
        WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION,
    )?;
    // SAFETY: a live request without extra headers or a body.
    unsafe {
        done(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        done(WinHttpReceiveResponse(request.0, null_mut()))?;
    }
    if number(&request, WINHTTP_QUERY_STATUS_CODE) != Some(200) {
        return Err(Problem::Server);
    }
    let total = number(&request, WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);
    if total.is_some_and(|t| t > limit.bytes) {
        return Err(Problem::Server);
    }
    let mut buffer = vec![0u8; 64 << 10];
    let mut so_far = 0u64;
    loop {
        let mut got = 0u32;
        // SAFETY: a buffer of the length given; the function waits until it has something.
        done(unsafe {
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut got,
            )
        })?;
        let piece = buffer.get(..got as usize).unwrap_or_default();
        if piece.is_empty() {
            break;
        }
        so_far += piece.len() as u64;
        if so_far > limit.bytes {
            return Err(Problem::Server);
        }
        if Instant::now() > end {
            return Err(Problem::Offline);
        }
        sink(piece, so_far, total).map_err(|_| Problem::Disk)?;
    }
    if total.is_some_and(|t| t != so_far) {
        return Err(Problem::Offline);
    }
    Ok(())
}

/// A header that is a number.
fn number(request: &Handle, what: u32) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: a live request; with this flag the function writes four bytes.
    let found = unsafe {
        WinHttpQueryHeaders(
            request.0,
            what | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut value).cast(),
            &mut size,
            null_mut(),
        )
    };
    (found != 0).then_some(value)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_https_addresses_are_split() {
        let to = split(crate::LIST_URL).unwrap();
        assert_eq!(
            (to.host, to.port, to.secure),
            ("balls0fsteel.github.io", 443, true)
        );
        assert_eq!(to.path, "/VaultBadger/update.txt");
        assert!(split(&format!("{}/v1.0.0/x.exe", crate::FILES_URL)).is_some());
        for bad in [
            "http://example.com/x",
            "https://",
            "https:///x",
            "https://a@b/x",
            "file:///c:/x",
            "x",
        ] {
            assert!(split(bad).is_none(), "{bad}");
        }
        assert_eq!(
            split("http://127.0.0.1:8000/x").is_some(),
            cfg!(feature = "test-channel")
        );
    }
}
