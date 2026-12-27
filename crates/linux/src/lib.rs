//! Linux session operations shared by GTK and the static terminal client.
#![forbid(unsafe_code)]
#![cfg(all(target_os = "linux", feature = "session"))]

#[cfg(feature = "linux-ui")]
pub mod desktop;
pub mod hwkey;
pub mod reader;
pub mod saving;
/// The preferences both clients keep in one file.
#[path = "desktop/settings.rs"]
pub mod settings;
pub mod sync;
