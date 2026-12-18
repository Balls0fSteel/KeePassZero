//! The stdio-to-socket relay behind `keepasszero-proxy` (Unix only, D1: a local socket,
//! never the network).
//!
//! The browser starts the proxy and speaks native-messaging frames on its stdin and stdout;
//! the app listens on a Unix domain socket and speaks the same frames. The relay copies
//! whole frames both ways and understands nothing in them. Every frame is bounded by
//! [`MAX_MESSAGE`](crate::framing::MAX_MESSAGE) before any allocation, and nothing is
//! logged.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::thread;

use crate::framing::{self, FrameError};

/// Why the relay stopped. No payload beyond the I/O kind.
#[derive(Debug)]
pub enum RelayEnd {
    /// The browser closed its end (clean end of stdin).
    BrowserClosed,
    /// The app closed the socket.
    AppClosed,
    /// A frame was too large, cut short, or an I/O call failed.
    Failed(FrameError),
}

/// Copy frames from `input` to `socket` and from `socket` to `output` until either side
/// ends; then close the socket and return why. The thread reading a closed or blocked
/// `input` is left to the process exit (a blocked stdin cannot be interrupted).
pub fn relay<I, O>(mut input: I, mut output: O, socket: UnixStream) -> RelayEnd
where
    I: Read + Send + 'static,
    O: Write + Send + 'static,
{
    let Ok(mut to_app) = socket.try_clone() else {
        return RelayEnd::Failed(FrameError::Io(io::Error::from(io::ErrorKind::Other)));
    };
    let mut from_app = socket;
    let closer = to_app.try_clone().ok();
    let (tx, rx) = mpsc::channel::<RelayEnd>();

    let tx_in = tx.clone();
    thread::spawn(move || {
        let end = loop {
            match framing::read_message(&mut input) {
                Ok(Some(msg)) => {
                    if let Err(e) = framing::write_message(&mut to_app, &msg) {
                        break RelayEnd::Failed(e);
                    }
                }
                Ok(None) => break RelayEnd::BrowserClosed,
                Err(e) => break RelayEnd::Failed(e),
            }
        };
        let _ = tx_in.send(end);
    });
    thread::spawn(move || {
        let end = loop {
            match framing::read_message(&mut from_app) {
                Ok(Some(msg)) => {
                    if let Err(e) = framing::write_message(&mut output, &msg) {
                        break RelayEnd::Failed(e);
                    }
                }
                Ok(None) => break RelayEnd::AppClosed,
                Err(e) => break RelayEnd::Failed(e),
            }
        };
        let _ = tx.send(end);
    });

    let end = rx.recv().unwrap_or(RelayEnd::AppClosed);
    if let Some(c) = closer {
        let _ = c.shutdown(Shutdown::Both);
    }
    end
}
