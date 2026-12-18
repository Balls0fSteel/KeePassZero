//! The stdio-to-pipe relay behind `keepasszero-proxy` on Windows (D1: a local named pipe,
//! never the network). Same job and limits as the Unix `relay`: whole frames both ways,
//! each bounded by [`MAX_MESSAGE`](crate::framing::MAX_MESSAGE) before any allocation,
//! nothing logged.

use std::io::{Read, Write};
use std::sync::mpsc;
use std::thread;

use crate::framing::{self, FrameError};
use crate::winpipe::Pipe;

/// Why the relay stopped. No payload beyond the I/O kind.
#[derive(Debug)]
pub enum RelayEnd {
    /// The browser closed its end (clean end of stdin).
    BrowserClosed,
    /// The app closed the pipe.
    AppClosed,
    /// A frame was too large, cut short, or an I/O call failed.
    Failed(FrameError),
}

/// Copy frames from `input` to `pipe` and from `pipe` to `output` until either side ends;
/// then cancel the pipe and return why. A blocked stdin is left to the process exit.
pub fn relay<I, O>(mut input: I, mut output: O, pipe: Pipe) -> RelayEnd
where
    I: Read + Send + 'static,
    O: Write + Send + 'static,
{
    let mut to_app = pipe.clone();
    let mut from_app = pipe.clone();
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
    pipe.shutdown();
    end
}
