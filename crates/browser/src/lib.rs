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

#![forbid(unsafe_code)]

pub mod app;
pub mod crypto;
pub mod framing;
#[cfg(unix)]
pub mod relay;
mod session;
pub mod socket;

pub use app::{
    AppError, BrowserApp, Consent, ConsentKind, ConsentRequest, Login, PairingDecision, SaveLogin,
    association_custom_data_key, decode_association_value, encode_association_value,
};
pub use session::{ErrorCode, PROTOCOL_VERSION, Session};
