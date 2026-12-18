//! Native-messaging framing: a 4-byte length in the machine's byte order, then UTF-8 JSON.

use std::io::{self, Read, Write};

/// Largest message we accept or send (1 MiB, the limit browsers put on messages *to* the
/// browser; a request from the browser is far smaller). Checked before any allocation.
pub const MAX_MESSAGE: usize = 1024 * 1024;

#[derive(Debug)]
pub enum FrameError {
    /// The announced or given length is above [`MAX_MESSAGE`].
    TooLarge,
    /// The stream ended inside a message.
    Truncated,
    Io(io::Error),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::TooLarge => f.write_str("message too large"),
            FrameError::Truncated => f.write_str("message truncated"),
            FrameError::Io(e) => write!(f, "I/O error: {}", e.kind()),
        }
    }
}

impl std::error::Error for FrameError {}

/// Read one message. `Ok(None)` is a clean end of stream before a new message started.
pub fn read_message<R: Read>(r: &mut R) -> Result<Option<Vec<u8>>, FrameError> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < len.len() {
        let Some(rest) = len.get_mut(got..) else { break };
        match r.read(rest) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(FrameError::Truncated),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(FrameError::Io(e)),
        }
    }
    let n = usize::try_from(u32::from_ne_bytes(len)).map_err(|_| FrameError::TooLarge)?;
    if n > MAX_MESSAGE {
        return Err(FrameError::TooLarge);
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            FrameError::Truncated
        } else {
            FrameError::Io(e)
        }
    })?;
    Ok(Some(buf))
}

/// Write one message and flush.
pub fn write_message<W: Write>(w: &mut W, body: &[u8]) -> Result<(), FrameError> {
    if body.len() > MAX_MESSAGE {
        return Err(FrameError::TooLarge);
    }
    let n = u32::try_from(body.len()).map_err(|_| FrameError::TooLarge)?;
    w.write_all(&n.to_ne_bytes()).map_err(FrameError::Io)?;
    w.write_all(body).map_err(FrameError::Io)?;
    w.flush().map_err(FrameError::Io)
}
