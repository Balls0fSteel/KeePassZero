//! Linux session operations shared by GTK and the static terminal client.
#![forbid(unsafe_code)]
#![cfg(all(target_os = "linux", feature = "session"))]

#[cfg(feature = "linux-ui")]
pub mod desktop;
pub mod hwkey;
pub mod reader;
pub mod saving;
pub mod sync;
