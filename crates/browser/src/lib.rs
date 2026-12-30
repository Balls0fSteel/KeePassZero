//! KeePassXC-Browser native-messaging protocol as a pure state machine (M8, D16).
//!
//! No I/O besides the framing helpers, no network (D1): a [`Session`] takes the bytes of one
//! request message, asks the app through [`BrowserApp`], and returns the bytes of the reply.
//! The proxy binary, the socket and the app wiring live outside this crate.
//!
//! Written from the public protocol description only (D5); see `docs/work/m8-browser.md`
//! for the document used and for the points that still need a black-box check.
//!
//! Nothing here logs, and no error carries a URL, title, user name or password (rule 4).

// Unsafe only in `winpipe` (Windows named pipes, D24); everywhere else it is forbidden.
#![cfg_attr(not(windows), forbid(unsafe_code))]
#![cfg_attr(windows, deny(unsafe_code))]

pub mod app;
pub mod crypto;
pub mod framing;
pub mod passkey;
#[cfg(unix)]
pub mod relay;
mod session;
pub mod socket;
#[cfg(windows)]
pub mod winpipe;
#[cfg(windows)]
pub mod winrelay;

pub use app::{
    AppError, BrowserApp, Consent, ConsentKind, ConsentRequest, Login, PairingDecision, SaveLogin,
    association_custom_data_key, decode_association_value, encode_association_value,
};
pub use session::{ErrorCode, PROTOCOL_VERSION, Session, state_message};
